use super::*;
use agentmind::live::{Doing, Turn};
use agentmind::steps::Kind;

#[test]
fn a_question_is_shown_whole_and_only_a_yes_for_once_is_given_from_here() {
    let options = |first: &str, group: Value| json!([{ "id": first, "kind": "approve", "group": group }, { "id": "allow-always-rules:[\"Shell(rm:*)\"]", "kind": "approve", "group": 1 }, { "id": "skip", "kind": "deny", "group": 2 }]);
    let ask = |options: Value| json!({ "type": "chat/toolCallReady", "toolCallId": "a", "toolInput": "rm cart.rs", "confirmationTitle": "Run outside of the sandbox", "invocationMessage": { "markdown": "Clean up" }, "options": options });
    let (once, longer) = (ask(options("allow-once", Value::Null)), ask(options("allow-session", 1.into())));
    let asked = wants("a", "bash", &once);
    assert_eq!((asked.open, asked.text.as_str()), (true, "Clean up\nRun outside of the sandbox\nrm cart.rs"));
    assert_eq!(
        [Answer::Allow, Answer::Deny, Answer::AllowSession].map(|answer| option(&once, &answer)),
        [Some("allow-once".into()), Some("skip".into()), None],
        "never what VS Code would keep"
    );
    assert_eq!(option(&longer, &Answer::AllowSession), Some("allow-session".into()));
    assert_eq!(wants("a", "bash", &longer).lasting.as_deref(), Some("Every use of bash"));
    assert_eq!(session_rules(r#"allow-session-rules:["Shell(rm:*)"]"#, "bash").as_deref(), Some("Shell(rm:*)"));
    assert!(!wants("a", "bash", &longer).open && wants("a", "bash", &ask(Value::Null)).open);
    assert_ne!(asked.id, wants("a", "bash", &longer).id, "one call can ask twice");
    assert!(!wants("a", "bash", &json!({ "toolInput": { "uri": "made-up:/long" } })).open, "nobody sees all of it");
    let (mut told, mut turn) = (Chat::default(), Turn::default());
    for (action, open) in [
        (json!({ "type": "chat/toolCallStart", "toolCallId": "a", "toolName": "bash" }), None),
        (once, Some(true)),
        (json!({ "type": "chat/toolCallConfirmed", "toolCallId": "a", "approved": true }), None),
    ] {
        told.action(&action).into_iter().for_each(|(did, at)| turn.take(did, at));
        assert_eq!(turn.live(now()).permission.map(|asked| asked.open), open, "{action}");
    }
}

#[test]
fn a_question_and_a_plan_get_their_answers_in_the_form_of_the_host() {
    let options = json!([{ "id": "autopilot", "label": "Autopilot" }, { "id": "interactive", "label": "Interactive" }]);
    let ask = |kind: &str, more: Value| {
        let mut one = json!({ "id": "answer", "kind": kind, "message": "Which one?", "options": options });
        one.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "kind": "inputRequest", "request": { "id": "r", "questions": [one] } })
    };
    let given = |part: &Value, picks: &[usize], words: &str| {
        let said = Said { picks: picks.into(), words: words.into() };
        answering(part, &"t".into(), &Answer::Says(vec![said]))
            .map(|action| action["answers"]["answer"]["value"].clone())
    };
    let one = ask("single-select", json!({ "allowFreeformInput": true }));
    assert_eq!(given(&one, &[0], "").unwrap(), json!({ "kind": "selected", "value": "autopilot" }));
    assert_eq!(given(&one, &[], "Neither").unwrap(), json!({ "kind": "text", "value": "Neither" }));
    let many = given(&ask("multi-select", json!({})), &[0, 1], "").unwrap();
    assert_eq!(many, json!({ "kind": "selected-many", "value": ["autopilot", "interactive"], "freeformValues": [] }));
    assert!(input(&ask("number", json!({}))["request"]).asks.is_empty());

    let mut plan = one;
    plan["request"]["planReview"] =
        json!({ "title": "Review the plan", "content": "Write the table", "planUri": "file:///p/plan.md" });
    let shown = asks(&plan).unwrap();
    assert!(shown.plan() && shown.text.ends_with("All of it: /p/plan.md"), "{shown:?}");
    assert_eq!(
        given(&plan, &[0], "").unwrap(),
        json!({ "kind": "selected", "value": "interactive" }),
        "never Autopilot"
    );
    plan["response"] = "accept".into();
    assert_eq!(asks(&plan), None);
}

/// A running turn as the stand-in host gives it, and what follows.
pub fn turn() -> Value {
    let message =
        json!({ "text": "Count the apples", "agent": { "uri": "made-up:/reviewer" }, "model": { "id": "glm-6" } });
    json!({ "id": "t", "startedAt": "2026-01-02T03:04:05.000Z", "message": message, "responseParts": [
        { "kind": "markdown", "id": "m1", "content": "I look." },
        { "kind": "toolCall", "toolCall": { "toolCallId": "c1", "toolName": "view", "status": "running", "toolInput": "{\"path\":\"/shop/cart.rs\"}" } },
    ] })
}

pub fn actions() -> Vec<Value> {
    vec![
        json!({ "type": "chat/toolCallComplete", "toolCallId": "c1", "result": {} }),
        json!({ "type": "chat/responsePart", "part": { "kind": "reasoning", "id": "r1", "content": "**Counting " } }),
        json!({ "type": "chat/reasoning", "partId": "r1", "content": "apples**\n\nThree so" }),
        json!({ "type": "chat/reasoning", "partId": "r1", "content": "", "duration": 1500 }),
    ]
}

#[test]
fn every_action_of_a_chat_changes_the_picture() {
    let mut told = Chat::default();
    let mut turn = Turn::default();
    let ran = |command: &str| Some(Doing::Uses(Kind::Ran, command.into()));
    let steps = [
        (json!({ "type": "chat/turnStarted", "startedAt": "2026-01-02T03:04:05.000Z" }), Some(Doing::Works), ""),
        (
            json!({ "type": "chat/toolCallStart", "toolCallId": "a", "toolName": "bash" }),
            Some(Doing::Uses(Kind::Ran, String::new())),
            "",
        ),
        (json!({ "type": "chat/toolCallReady", "toolCallId": "a", "toolInput": "ls -l" }), Some(Doing::Asks), ""),
        (json!({ "type": "chat/toolCallConfirmed", "toolCallId": "a", "approved": true }), ran("ls -l"), ""),
        (json!({ "type": "chat/toolCallComplete", "toolCallId": "a" }), Some(Doing::Works), ""),
        (json!({ "type": "chat/inputRequested", "request": { "id": "q" } }), Some(Doing::Asks), ""),
        (json!({ "type": "chat/inputCompleted", "requestId": "q" }), Some(Doing::Works), ""),
        (
            json!({ "type": "chat/responsePart", "part": { "kind": "markdown", "id": "m", "content": "There " } }),
            Some(Doing::Works),
            "There",
        ),
        (json!({ "type": "chat/delta", "partId": "m", "content": "are three" }), Some(Doing::Works), "There are"),
        (
            json!({ "type": "chat/toolCallStart", "toolCallId": "b", "toolName": "bash" }),
            Some(Doing::Uses(Kind::Ran, String::new())),
            "There are three",
        ),
        (
            json!({ "type": "chat/toolCallReady", "toolCallId": "b", "toolInput": "pwd", "confirmed": "setting" }),
            ran("pwd"),
            "There are three",
        ),
        (
            json!({ "type": "chat/responsePart", "part": { "kind": "markdown", "id": "n", "content": ", all done" } }),
            ran("pwd"),
            "There are three, all",
        ),
        (json!({ "type": "chat/turnComplete", "duration": 9 }), None, "There are three, all done"),
    ];
    for (action, doing, words) in steps {
        told.action(&action).into_iter().for_each(|(did, at)| turn.take(did, at));
        let live = turn.live(now());
        assert_eq!((live.doing, live.words.concat().as_str()), (doing, words), "{action}");
    }
    assert_eq!(seconds("2026-01-02T03:04:05.000Z"), Some(1767323045));

    // A page that opens while the input of a tool is still being written.
    let half = json!({ "toolCallId": "k", "toolName": "bash", "status": "streaming", "toolInput": "export GITHUB_TOKEN=ghp_a1B2a1" });
    let mut turn = Turn::default();
    told.joined(&json!({ "responseParts": [{ "kind": "toolCall", "toolCall": half }] }))
        .into_iter()
        .for_each(|(did, at)| turn.take(did, at));
    assert_eq!(turn.live(now()).doing, Some(Doing::Uses(Kind::Ran, String::new())));
}
