use super::*;
use agentmind::steps::Kind;

fn state(state: &str) -> Value {
    json!({ "type": "system", "subtype": "session_state_changed", "state": state })
}

fn event(event: Value) -> Value {
    json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null })
}

fn uses(id: &str, parent: Value) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": parent, "message": { "content": [{ "type": "tool_use", "id": id, "name": "Bash" }] } })
}

fn result(id: &str, parent: Value, failed: bool) -> Value {
    let part = json!({ "type": "tool_result", "tool_use_id": id, "content": "made up", "is_error": failed });
    json!({ "type": "user", "parent_tool_use_id": parent, "message": { "content": [part] } })
}

fn heard(rows: &[Value]) -> Now {
    let mut now = Now::new("line-1".into(), false);
    assert_eq!(std::mem::take(&mut now.notes), [Note::Log(What::ProgramStarted, String::new())]);
    rows.iter().for_each(|row| assert_eq!(now.hear(row), None));
    now
}

#[test]
fn a_turn_is_told_piece_by_piece() {
    let delta = |delta: Value| event(json!({ "type": "content_block_delta", "index": 0, "delta": delta }));
    let block = |block: Value| event(json!({ "type": "content_block_start", "index": 0, "content_block": block }));
    let (begins, stops) =
        (event(json!({ "type": "message_start" })), event(json!({ "type": "content_block_stop", "index": 0 })));
    let mut other = delta(json!({ "type": "text_delta", "text": "of a sub-agent" }));
    other["parent_tool_use_id"] = "tool-9".into();
    let now = heard(&[
        state("running"),
        begins.clone(),
        block(json!({ "type": "text", "text": "" })),
        delta(json!({ "type": "text_delta", "text": "I " })),
        delta(json!({ "type": "text_delta", "text": "look." })),
        other,
        stops.clone(),
        begins,
        block(json!({ "type": "tool_use", "id": "tool-1", "name": "Bash", "input": {} })),
        delta(json!({ "type": "input_json_delta", "partial_json": r#"{"command":"ls"}"# })),
        stops,
        uses("tool-1", Value::Null),
        result("tool-1", Value::Null, true),
    ]);
    let told: Vec<Did> = now.heard.so_far.into_iter().map(|(did, _)| did).collect();
    let tool =
        |about: &str| Did::Uses { id: "tool-1".into(), kind: Kind::Ran, about: about.into(), why: String::new() };
    assert_eq!(
        told,
        [
            Did::Began,
            Did::Turn("line-1-1".into()),
            Did::Says { id: "1/0".into(), text: "I look.".into(), more: false },
            Did::Ends("1/0".into()),
            tool(""),
            tool("ls"),
            Did::Fails { id: "tool-1".into(), output: "made up".into() },
        ]
    );
}

#[test]
fn only_a_silent_server_counts_as_silence() {
    let silent = |rows: &[Value]| heard(rows).silent(Duration::ZERO);
    let (runs, asks) = (
        state("running"),
        json!({ "type": "control_request", "request_id": "q", "request": { "subtype": "can_use_tool", "tool_name": "Bash", "input": {} } }),
    );
    let retry = |limit: Value| json!({ "type": "system", "subtype": "api_retry", "usage_limit": limit });
    assert!(silent(std::slice::from_ref(&runs)));
    assert!(!silent(&[]) && !silent(&[runs.clone(), state("idle")]));
    assert!(!silent(&[runs.clone(), asks]));
    assert!(!silent(&[runs.clone(), uses("a", Value::Null), uses("b", json!("a")), result("b", json!("a"), false)]));
    assert!(silent(&[runs.clone(), uses("a", Value::Null), result("a", Value::Null, false)]));
    assert!(!silent(&[runs.clone(), retry(json!({ "resets_at": 1 }))]), "a used-up limit takes its time");
    assert!(silent(&[runs.clone(), retry(json!({ "resets_at": 1 })), retry(Value::Null)]));
    assert!(!heard(&[runs]).silent(Duration::from_secs(60)));
}

#[test]
fn words_arrive_when_they_come_back() {
    let mut now = heard(&[]);
    now.prompted("a", "key-a", "one");
    now.prompted("b", "key-b", "two");
    assert!(now.busy() && now.waits("a"));
    now.hear(&json!({ "type": "system", "subtype": "status", "status": "requesting", "user_message_uuids": ["a"] }));
    assert!(
        !now.waits("a") && now.waits("b") && now.notes.is_empty(),
        "it works on them, and has not said that it kept them"
    );
    now.hear(&json!({ "type": "user", "uuid": "a", "isReplay": true, "message": { "content": "one" } }));
    now.back("b");
    assert_eq!(now.notes, [Note::Read("key-a".into()), Note::Back("key-b".into())]);
    assert!(!now.busy());
    // An older Claude Code does not say when it is free.
    now.hear(&json!({ "type": "system", "subtype": "init", "permissionMode": "plan" }));
    assert!(now.busy() && now.mode.as_deref() == Some("plan"));
    now.hear(&json!({ "type": "result" }));
    assert!(!now.busy());
}

#[test]
fn a_question_gets_one_answer_and_only_what_was_offered() {
    let asks = |more: Value| {
        let mut request = json!({ "subtype": "can_use_tool", "tool_name": "Bash", "input": { "command": "ls" },
            "permission_suggestions": [{ "type": "addRules", "behavior": "allow", "destination": "localSettings", "rules": [{ "toolName": "Bash", "ruleContent": "ls *" }] }] });
        request.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "type": "control_request", "request_id": "q", "request": request })
    };
    let mut now = heard(&[asks(json!({}))]);
    assert_eq!(now.asks(), Some(false));
    let given = now.permitted("q", &Answer::AllowSession).unwrap();
    let given = &given["response"]["response"];
    assert_eq!(
        (&given["updatedInput"], &given["updatedPermissions"][0]["destination"]),
        (&json!({ "command": "ls" }), &json!("session"))
    );
    assert_eq!((now.permitted("q", &Answer::Allow), now.asks()), (None, None));
    let mut now = heard(&[asks(json!({ "auto_mode_unchecked": true }))]);
    assert_eq!(now.permitted("q", &Answer::AllowSession), None);
    now.hear(&json!({ "type": "control_cancel_request", "request_id": "q" }));
    assert_eq!(now.permitted("q", &Answer::Allow), None);
    let other = now.hear(&json!({ "type": "control_request", "request_id": "r", "request": { "subtype": "new" } }));
    assert_eq!(other.unwrap()["response"]["subtype"], "error");
}

#[test]
fn without_checks_only_a_question_still_waits_for_the_person() {
    let asks = |id: &str, tool: &str, input: Value| json!({ "type": "control_request", "request_id": id, "request": { "subtype": "can_use_tool", "tool_name": tool, "input": input } });
    let question =
        json!({ "questions": [{ "question": "Which one?", "options": [{ "label": "A" }, { "label": "B" }] }] });
    let mut now = heard(&[asks("a", "Bash", json!({ "command": "ls" })), asks("b", "AskUserQuestion", question)]);
    let given = now.freed();
    assert_eq!(given.len(), 1, "{given:?}");
    assert_eq!((&given[0]["response"]["request_id"], now.asks()), (&json!("a"), Some(true)));
    let next = now.hear(&asks("c", "Bash", json!({ "command": "make" }))).unwrap();
    assert_eq!(next["response"]["response"], json!({ "behavior": "allow", "updatedInput": { "command": "make" } }));
    now.hear(&json!({ "type": "system", "subtype": "status", "permissionMode": "default" }));
    assert_eq!(now.mode.as_deref(), Some(BYPASS));
}

/// What the real Claude Code said, see `examples/real_claude.rs`.
fn real(name: &str) -> (Vec<Did>, Vec<Option<bool>>, Now) {
    let file = format!("{}/tests/real/claude-2.1.358/{name}.jsonl", env!("CARGO_MANIFEST_DIR"));
    let (mut now, mut asked) = (heard(&[]), Vec::new());
    let (_, told) = now.heard.join();
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let line: Value = serde_json::from_str(line).unwrap();
        let row = &line["row"];
        if line["side"] == "out" {
            now.hear(row);
        } else if row["type"] == "user" {
            now.prompted(row["uuid"].as_str().unwrap(), "key", row["message"]["content"].as_str().unwrap());
        } else if row["request"]["subtype"] == "interrupt" {
            now.stops = true;
        }
        asked.push(now.asks());
    }
    (told.try_iter().map(|(did, _)| did).collect(), asked, now)
}

#[test]
fn the_real_program_is_understood() {
    let ended = |name: &str| {
        let (told, asked, now) = real(name);
        assert!(!now.busy() && told.last() == Some(&Did::Over), "{name}: {told:?}");
        (told, asked, now.notes)
    };
    let (told, _, notes) = ended("start");
    assert_eq!(notes, [Note::Read("key".into()), Note::Read("key".into())]);
    assert!(told.iter().any(|did| matches!(did, Did::Says { text, .. } if text.contains("ready"))), "{told:?}");
    let (_, asked, notes) = ended("question");
    assert!(asked.contains(&Some(true)) && !notes.contains(&Note::Failed));
    let (_, asked, notes) = ended("stop-in-command");
    assert!(asked.contains(&Some(false)) && !notes.contains(&Note::Failed));
    assert!(!ended("stop").2.contains(&Note::Failed));
    let (told, _, notes) = ended("offline");
    assert!(told.contains(&Did::Word("No answer from Claude, try 9 of 10".into())), "{told:?}");
    assert!(notes.contains(&Note::Unreached) && !notes.contains(&Note::Failed), "{notes:?}");
}

#[test]
fn the_list_has_the_skills_of_claude_code_and_not_what_only_its_terminal_shows() {
    let one = |name: &str, builtin: bool| json!({ "name": name, "description": "Made up", "builtin": builtin });
    let commands = json!([
        one("compact", true),
        one("dataviz", true),
        one("doctor", true),
        one("config", true),
        one("ship", false),
        one("_hidden", false)
    ]);
    let names = |now: &Now| now.commands.iter().map(|command| command.name.clone()).collect::<Vec<_>>();
    let mut now = Now::new("line-1".into(), false);
    now.begins(&json!({ "commands": commands }));
    assert_eq!(names(&now), ["ship", "compact"], "an older Claude Code keeps the six, and the person's own come first");
    let (skills, terminal) = (["dataviz", "doctor", "ship"], ["doctor"]);
    let init = json!({ "type": "system", "subtype": "init", "skills": skills, "terminal_slash_commands": terminal });
    now.hear(&init);
    assert!(now.relisted);
    assert_eq!(names(&now), ["ship", "compact", "dataviz"], "the six stay");
    let listed = now.listed();
    let shown: Vec<_> = listed.as_array().unwrap().iter().filter(|one| one["builtin"] == false).collect();
    assert_eq!(shown.len(), 3, "the file for later lists has the same: {listed}");
}
