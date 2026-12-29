use super::*;
use agentmind::live::{Doing, Turn};

fn event(method: &str, params: Value) -> Value {
    json!({ "method": method, "params": params, "emittedAtMs": 20_000 })
}

#[test]
fn the_running_turn_and_all_that_follows() {
    let (mut told, mut turn) = (Told::default(), Turn::default());
    let command = json!({ "type": "commandExecution", "id": "c", "command": "/bin/sh -lc 'ls'", "commandActions": [{ "type": "listFiles", "command": "ls" }] });
    let items = json!([
        { "type": "agentMessage", "id": "a", "text": "Said long ago", "startedAtMs": 1000, "completedAtMs": 2000 },
        { "type": "agentMessage", "id": "b", "text": "Cut off", "startedAtMs": 3000, "completedAtMs": null },
        { "type": "reasoning", "id": "r", "summary": ["**One**", "**Counting apples**\n\nI look"], "startedAtMs": 10000, "completedAtMs": null }
    ]);
    told.joined(&json!({ "status": "inProgress", "startedAt": 1, "items": items }))
        .into_iter()
        .for_each(|(did, at)| turn.take(did, at));
    let live = turn.live(20);
    assert_eq!((live.doing, live.since, live.words), (Some(Doing::Thinks("Counting apples".into())), Some(1), vec![]));

    let mut after = |method: &str, params: Value| {
        told.message(&event(method, params)).into_iter().for_each(|(did, at)| turn.take(did, at));
        turn.live(20)
    };
    assert_eq!(
        after("item/reasoning/summaryTextDelta", json!({ "itemId": "r", "summaryIndex": 1, "delta": " closely. " }))
            .thought,
        "I look closely."
    );
    let next = after("item/reasoning/summaryPartAdded", json!({ "itemId": "r", "summaryIndex": 2 }));
    assert_eq!((next.doing, next.thought), (Some(Doing::Thinks(String::new())), String::new()));
    assert_eq!(after("item/started", json!({ "item": command })).doing, Some(Doing::Uses(Kind::Ran, "ls".into())));
    assert_eq!(after("item/completed", json!({ "item": command })).doing, Some(Doing::Works));
    after("item/started", json!({ "item": { "type": "agentMessage", "id": "m", "text": "" } }));
    assert_eq!(
        after("item/agentMessage/delta", json!({ "itemId": "m", "delta": "Three apples so far, " })).words,
        ["Three apples so far,"]
    );
    let whole = json!({ "type": "agentMessage", "id": "m", "text": "Three apples so far, all red." });
    assert_eq!(after("item/completed", json!({ "item": whole })).words, ["Three apples so far, all red."]);
    // A follow-up joins. What it was writing it writes again, and it could end in a piece of a secret.
    after("item/started", json!({ "item": { "type": "agentMessage", "id": "n", "text": "" } }));
    assert_eq!(
        after("item/agentMessage/delta", json!({ "itemId": "n", "delta": "The key ghp_a1B2" })).words[1..],
        ["The key"]
    );
    assert_eq!(
        after("item/started", json!({ "item": { "type": "userMessage", "id": "u" } })).words,
        ["Three apples so far, all red."]
    );
    assert_eq!(after("turn/completed", json!({})).doing, None);
    assert_eq!(told.joined(&json!({ "status": "completed" })).len(), 1);
}

#[test]
fn every_file_of_a_change_is_a_step() {
    let (mut told, mut turn) = (Told::default(), Turn::default());
    let change =
        json!({ "type": "fileChange", "id": "f", "changes": [{ "path": "/w/a, b.rs" }, { "path": "/w/c.rs" }] });
    let running = json!({ "status": "inProgress", "startedAt": 1, "items": [change] });
    told.joined(&running).into_iter().for_each(|(did, at)| turn.take(did, at));
    let steps: Vec<_> = turn.live(20).steps.into_iter().map(|now| now.step.text).collect();
    assert_eq!(steps, ["/w/a, b.rs", "/w/c.rs"]);
}

#[test]
fn what_its_review_denied_is_shown_and_not_allowed_from_here() {
    let review = |status: &str| {
        let action = json!({ "type": "command", "command": "rm -r made-up", "cwd": "/shop", "source": "shell" });
        let review = json!({ "status": status, "rationale": "It deletes files" });
        event("item/autoApprovalReview/completed", json!({ "reviewId": "r1", "action": action, "review": review }))
    };
    let mut told = Told::default();
    assert!(told.message(&review("approved")).is_empty());
    let all = told.message(&review("denied"));
    let [(Did::Blocked(blocked), _)] = &all[..] else { panic!("{all:?}") };
    let shown = (blocked.text.as_str(), blocked.reason.as_str(), blocked.open);
    assert_eq!(shown, ("rm -r made-up", "It deletes files", false));
}

#[test]
fn a_question_waits_until_the_terminal_answered_it() {
    let (mut told, mut turn) = (Told::default(), Turn::default());
    let ask = |params: Value| json!({ "id": 0, "method": "item/commandExecution/requestApproval", "params": params, "emittedAtMs": 20_000 });
    let command = ask(
        json!({ "itemId": "c", "command": "/bin/zsh -lc 'rm cart.rs'", "cwd": "/shop", "reason": "It is old", "availableDecisions": ["accept", "cancel"] }),
    );
    for (message, doing) in [
        (event("turn/started", json!({})), Doing::Works),
        (command, Doing::Asks),
        (event("serverRequest/resolved", json!({ "requestId": 0 })), Doing::Works),
    ] {
        told.message(&message).into_iter().for_each(|(did, at)| turn.take(did, at));
        assert_eq!(turn.live(20).doing, Some(doing));
    }
    let mut asks = |method: &str, params: Value| {
        let told = told.message(&json!({ "id": 7, "method": method, "params": params })).pop().unwrap().0;
        let Did::Wants(asked) = told else { panic!("{told:?}") };
        (asked.id, asked.open, asked.text)
    };
    let run = "item/commandExecution/requestApproval";
    let all = json!({ "itemId": "c", "command": "rm cart.rs", "cwd": "/shop", "additionalPermissions": { "network": { "enabled": true } } });
    assert_eq!(
        asks(run, all),
        (
            "ask/7/c".into(),
            true,
            "rm cart.rs\nadditionalPermissions: {\"network\":{\"enabled\":true}}\ncwd: /shop".into()
        )
    );
    assert!(
        !asks(run, json!({ "command": "ls", "availableDecisions": ["acceptForSession"] })).1,
        "a yes would hold for longer"
    );
    assert!(!asks(run, json!({ "command": "ls", "kind": "writeStdin" })).1);
    let lasting = |params: Value| Told::default().wants("a".into(), &params, true).lasting;
    let mut both = json!({ "command": "ls", "availableDecisions": ["accept", "acceptForSession"] });
    assert_eq!(lasting(both.clone()).as_deref(), Some("This same command in the same folder"));
    both["networkApprovalContext"] = json!({ "host": "shop.test", "protocol": "https" });
    assert_eq!(lasting(both).as_deref(), Some("Connections to https://shop.test"));
    assert_eq!(lasting(json!({ "command": "ls", "availableDecisions": ["accept"] })), None);
    let change = "item/fileChange/requestApproval";
    assert!(!asks(change, json!({ "itemId": "f" })).1, "nobody knows what it changes");
    let file = json!([{ "path": "cart.rs", "kind": { "type": "update" }, "diff": "-one\n+two" }]);
    told.began(&json!({ "type": "fileChange", "id": "f", "changes": file }));
    let Did::Wants(asked) =
        told.message(&json!({ "id": 8, "method": change, "params": { "itemId": "f" } })).pop().unwrap().0
    else {
        panic!()
    };
    assert_eq!(asked.lasting.as_deref(), Some("All changes to cart.rs"));
    assert_eq!((asked.open, asked.about, asked.text), (true, "cart.rs".into(), "update cart.rs\n-one\n+two".into()));
}

#[test]
fn own_words_are_a_note_as_in_the_terminal_and_a_secret_is_typed_there() {
    let option = |label: &str| json!({ "label": label, "description": "" });
    let ask = |id: &str, options: Value, other: bool, secret: bool| json!({ "id": id, "header": "x", "question": "Which one?", "options": options, "isOther": other, "isSecret": secret });
    let asked = |questions: Value| Told::default().wants("a".into(), &json!({ "questions": questions }), false);
    let both =
        json!([ask("one", json!([option("Red"), option("Blue")]), true, false), ask("two", Value::Null, false, false)]);
    let shown = asked(both);
    assert_eq!((shown.open, shown.asks.len(), shown.asks[1].own), (false, 2, true));
    let said = |picks: &[usize], words: &str| Said { picks: picks.into(), words: words.into() };
    let given = |one: Said| answers(&shown, &[one, said(&[], "Soon")]).map(|given| given["answers"].clone());
    assert_eq!(
        given(said(&[1], "")).unwrap(),
        json!({ "one": { "answers": ["Blue"] }, "two": { "answers": ["user_note: Soon"] } })
    );
    assert_eq!(
        given(said(&[], "Green")).unwrap()["one"],
        json!({ "answers": ["None of the above", "user_note: Green"] })
    );
    assert!(asked(json!([ask("one", Value::Null, false, true)])).asks.is_empty());
}
