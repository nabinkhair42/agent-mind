use super::*;
use agentmind::live::{Doing, Turn};

fn row(method: &str, params: Value) -> Value {
    let mut params = params;
    params["threadId"] = "t".into();
    json!({ "method": method, "params": params, "emittedAtMs": 20_000 })
}

fn working() -> Now {
    let mut now = Now::new();
    now.notes.clear();
    now.thread = "t".into();
    now.begun = Some((3, None));
    now.unread.push("key".into());
    assert!(now.busy());
    now.answered(3, Ok(json!({ "turn": { "id": "turn-1" } })));
    assert_eq!(now.hear(&row("turn/started", json!({ "turn": { "id": "turn-1" } }))), None);
    assert_eq!(now.heard.so_far.len(), 2, "it began once");
    now
}

fn ends(now: &mut Now, status: &str, error: Value) {
    let turn = json!({ "id": "turn-1", "status": status, "error": error });
    assert_eq!(now.hear(&row("turn/completed", json!({ "turn": turn }))), None);
    assert!(!now.busy() && now.heard.so_far.is_empty());
}

fn wrote_down(now: &mut Now) {
    now.hear(&row(
        "item/completed",
        json!({ "item": { "type": "userMessage", "id": "u", "clientId": "agentmind-key" } }),
    ));
}

#[test]
fn the_end_of_a_turn_says_what_became_of_the_words() {
    let mut now = working();
    wrote_down(&mut now);
    ends(&mut now, "completed", Value::Null);
    assert_eq!(now.notes, [Note::Read("key".into())]);

    let mut now = working();
    now.stops = true;
    ends(&mut now, "interrupted", Value::Null);
    assert_eq!(now.notes, [Note::Unread("key".into())], "a stop came first");

    let error = |info: &str| json!({ "message": "Made up", "codexErrorInfo": info });
    let mut now = working();
    ends(&mut now, "failed", error("usageLimitExceeded"));
    assert_eq!(now.notes, [Note::Unread("key".into())], "they go again when there is credit");

    let mut now = working();
    wrote_down(&mut now);
    now.hear(&row("error", json!({ "error": error("serverOverloaded"), "willRetry": false })));
    ends(&mut now, "failed", Value::Null);
    assert_eq!(now.notes[1], Note::Failed("Codex stopped with an error. Made up".into(), None));

    let mut now = working();
    now.lost(Some(1));
    assert!(now.gone && !now.busy());
    assert_eq!(now.notes, [Note::Log(What::ProgramEnded, "code 1".into())], "`cut_off` looks after the words");
}

#[test]
fn what_nobody_can_answer_is_refused_and_an_answer_counts_once() {
    let ask = |id: u64, thread: &str, method: &str, params: Value| {
        let mut row = row(method, params);
        (row["id"], row["params"]["threadId"]) = (id.into(), thread.into());
        row
    };
    let run = "item/commandExecution/requestApproval";
    let mut now = working();
    assert_eq!(now.hear(&ask(0, "t", run, json!({ "itemId": "c", "command": "ls" }))), None);
    assert_eq!((now.asks(), now.permitted("ask/0/c", &Answer::AllowSession)), (Some(false), None));
    assert_eq!(now.permitted("ask/0/c", &Answer::Allow), Some((json!(0), json!({ "decision": "accept" }))));
    assert_eq!((now.asks(), now.permitted("ask/0/c", &Answer::Allow)), (None, None));

    // A sub-agent is a thread of its own, and asks the same person.
    let change = "item/fileChange/requestApproval";
    let decline = Some(json!({ "decision": "decline" }));
    assert_eq!(now.hear(&ask(1, "helper", change, json!({ "itemId": "f" }))), decline, "nobody knows what it changes");
    let file = json!({ "type": "fileChange", "id": "f", "changes": [{ "path": "cart.rs", "kind": { "type": "update" }, "diff": "+two" }] });
    let mut began = row("item/started", json!({ "item": file }));
    began["params"]["threadId"] = "helper".into();
    now.hear(&began);
    assert_eq!(now.hear(&ask(2, "helper", change, json!({ "itemId": "f" }))), None);
    now.hear(&row("serverRequest/resolved", json!({ "requestId": 2 })));
    assert_eq!(now.asks(), None);

    assert_eq!(now.hear(&ask(3, "t", run, json!({ "itemId": "c", "command": "x".repeat(BODY + 1) }))), decline);
    let given = now.hear(&ask(4, "t", "mcpServer/elicitation/request", json!({ "message": "Which?" })));
    assert_eq!(given.unwrap()["action"], "decline");
    assert_eq!(now.hear(&ask(5, "t", "something/new", json!({}))), Some(Value::Null));
    ends(&mut now, "completed", Value::Null);
    assert_eq!(now.hear(&ask(6, "t", run, json!({ "itemId": "c", "command": "ls" }))), decline, "no page shows it");
}

/// What the real Codex said: all that a page hears, whether it asked, and how it ended. Each recording can have several
/// programs, and each says hello first.
fn real(name: &str) -> (Vec<Did>, bool, Vec<Note>, Now) {
    let file = format!("{}/tests/real/codex-0.180.0/{name}.jsonl", env!("CARGO_MANIFEST_DIR"));
    let (mut now, mut notes, mut told, mut asked, mut opens) = (Now::new(), Vec::new(), Vec::new(), false, Value::Null);
    let mut page = now.heard.join().1;
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let line: Value = serde_json::from_str(line).unwrap();
        let (row, method) = (&line["row"], line["row"]["method"].as_str().unwrap_or_default());
        if line["side"] == "in" {
            match method {
                "initialize" => {
                    now.lost(None);
                    told.extend(page.try_iter().map(|(did, _)| did));
                    notes.append(&mut now.notes);
                    now = Now::new();
                    page = now.heard.join().1;
                }
                "thread/start" | "thread/resume" => opens = row["id"].clone(),
                "turn/start" => {
                    now.begun = Some((row["id"].as_u64().unwrap(), None));
                    now.unread.push("key".into());
                }
                "turn/interrupt" => now.stops = true,
                "" => {
                    assert!(now.permitted(now.asks.keys().next().unwrap().clone().as_str(), &Answer::Allow).is_some())
                }
                _ => {}
            }
        } else if row["method"].is_null() {
            if row["id"] == opens {
                now.thread = row["result"]["thread"]["id"].as_str().unwrap().into();
            }
            now.answered(row["id"].as_u64().unwrap(), Ok(row["result"].clone()));
        } else {
            assert_eq!(now.hear(row), None, "{row}");
            // Its own check named no follow-up.
            if row["params"]["item"]["type"] == "userMessage" && method == "item/completed" {
                now.read("agentmind-key");
            }
        }
        asked |= now.asks() == Some(false);
    }
    told.extend(page.try_iter().map(|(did, _)| did));
    notes.append(&mut now.notes);
    (told, asked, notes, now)
}

#[test]
fn the_real_program_is_understood() {
    let ended = |name: &str| {
        let (told, asked, mut notes, now) = real(name);
        assert!(!now.busy() && told.last() == Some(&Did::Over), "{name}: {told:?}");
        notes.retain(|note| !matches!(note, Note::Log(..)));
        (told, asked, notes)
    };
    let says = |told: &[Did], word: &str| {
        told.iter().any(|did| matches!(did, Did::Says { text, more: false, .. } if text.contains(word)))
    };
    let read = || Note::Read("key".into());
    let (told, _, notes) = ended("start");
    assert!(says(&told, "ready") && notes == [read(), read()], "{notes:?}");
    let (told, asked, notes) = ended("permission");
    assert!(asked && says(&told, "Created") && notes == [read()], "{notes:?}");
    // Twice stopped, once in the middle of a command, and then it goes on.
    let (told, _, notes) = ended("stop");
    assert_eq!((told.iter().filter(|did| **did == Did::Over).count(), notes.len()), (3, 3));
    assert!(says(&told, "after") && !notes.iter().any(|note| matches!(note, Note::Failed(..))));
    let (told, _, notes) = ended("quit-and-return");
    let word = |text: &str| Did::Word(text.into());
    assert!(says(&told, "back") && told.contains(&word("Reconnecting… 1/5")) && notes == [read(), read()]);

    // Without a connection it works on, and says why nothing comes.
    let (told, _, _, now) = real("offline");
    assert!(now.busy() && told.contains(&word("Reconnecting… 5/5")), "{told:?}");
    let mut turn = Turn::default();
    now.heard.so_far.iter().for_each(|(did, at)| turn.take(did.clone(), *at));
    let live = turn.live(agentmind::live::now());
    assert_eq!((live.word.as_str(), live.doing), ("Reconnecting… waiting for network", Some(Doing::Works)));
}

#[test]
fn a_command_goes_on_after_its_turn_and_keeps_the_program() {
    let mut now = working();
    let item = |id: &str, more: Value| {
        let mut item = json!({ "type": "commandExecution", "id": id, "command": "npm run dev", "processId": "7" });
        item.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "item": item })
    };
    now.hear(&row("item/started", item("short", json!({}))));
    now.hear(&row("item/completed", item("short", json!({ "exitCode": 0 }))));
    now.hear(&row("item/started", item("long", json!({}))));
    assert!(!now.serves(), "the turn waits for it");
    ends(&mut now, "completed", Value::Null);
    now.hear(&row("item/commandExecution/outputDelta", json!({ "itemId": "long", "delta": "It serves" })));
    assert!(now.serves());
    now.hear(&row("item/completed", item("long", json!({ "exitCode": 2 }))));
    assert!(!now.serves());
    let all: Vec<_> = now.behind().map(|task| (&*task.id, task.state, task.code, task.text.as_deref())).collect();
    assert_eq!(all, [("long", State::Failed, Some(2), Some("It serves"))]);
}
