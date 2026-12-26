use super::*;
use serde_json::json;

fn read(agent: Agent, rows: &[Value]) -> Breakdown {
    let mut tally = Tally::default();
    rows.iter().for_each(|row| tally.row(agent, row));
    tally.breakdown().unwrap()
}

fn part(found: &Breakdown, part: Part) -> i64 {
    found.parts.iter().find(|(one, _)| *one == part).map_or(0, |(_, n)| *n)
}

fn said(id: &str, cached: i64, fresh: i64, output: i64, content: Value) -> Value {
    json!({"type":"assistant","message":{"id":id,"content":[content],"usage":{"input_tokens":fresh,"cache_read_input_tokens":cached,"output_tokens":output}}})
}

#[test]
fn the_parts_add_up_to_what_claude_code_wrote_down() {
    let result = |id: &str, text: String| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":text}]}});
    let mut rows = vec![
        json!({"type":"user","message":{"content":"x".repeat(400)}}),
        json!({"type":"attachment","attachment":{"type":"skill_listing","content":"x".repeat(800),"names":["a"]}}),
        // One answer in two rows, whose tokens count once.
        said("m1", 0, 5300, 100, json!({"type":"thinking","thinking":""})),
        said(
            "m1",
            0,
            5300,
            100,
            json!({"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"x".repeat(80)}}),
        ),
        json!({"type":"user","isSidechain":true,"message":{"content":"x".repeat(9000)}}),
        result("t1", "x".repeat(4000)),
        said("m2", 5400, 1000, 50, json!({"type":"tool_use","id":"t2","name":"Bash","input":{"command":"ls"}})),
        result("t2", "x".repeat(40)),
    ];
    let found = read(Agent::Claude, &rows);
    assert_eq!((found.used(), found.bars.len()), (6450, 2));
    // The first answer reads more than what was said: how the agent works, and its tools.
    assert_eq!([Part::Messages, Part::Skills, Part::System].map(|one| part(&found, one)), [100, 200, 5000]);
    assert_eq!([Part::Files, Part::Thinking, Part::Shell].map(|one| part(&found, one)), [1020, 80, 50]);
    let last = found.bars.last().unwrap();
    assert_eq!((last.answer, last.part, last.added, last.used, last.cached), (2, Part::Files, 1050, 6450, 84));

    // Far more than the texts explain is not put on them. What an agent leaves out goes, thoughts first.
    rows.push(said("m3", 6450, 550, 0, json!({"type":"text","text":""})));
    let found = read(Agent::Claude, &rows);
    assert_eq!((part(&found, Part::Shell), part(&found, Part::Notices), found.used()), (70, 530, 7000));
    rows.push(said("m4", 6000, 0, 0, json!({"type":"text","text":""})));
    let found = read(Agent::Claude, &rows);
    assert_eq!((part(&found, Part::Thinking), found.used(), found.bars.last().unwrap().added), (0, 6000, 0));

    // A shorter session begins again.
    rows.extend([
        json!({"type":"system","subtype":"compact_boundary"}),
        json!({"type":"user","message":{"content":"x".repeat(400)}}),
        said("m5", 0, 5100, 10, json!({"type":"text","text":"Hi"})),
    ]);
    let found = read(Agent::Claude, &rows);
    assert_eq!(found.parts, [(Part::Messages, 110), (Part::System, 5000)]);
    assert_eq!(found.bars.len(), 1);
}

#[test]
fn codex_says_its_numbers_after_the_answer_and_sometimes_twice() {
    let count = |total: i64, input: i64, output: i64| {
        let last = json!({"input_tokens":input,"cached_input_tokens":0,"output_tokens":output,"reasoning_output_tokens":20,"total_tokens":input + output});
        json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":total},"last_token_usage":last,"model_context_window":200_000}}})
    };
    let item = |payload: Value| json!({"type":"response_item","payload":payload});
    let says = |role: &str, text: String| {
        item(json!({"type":"message","role":role,"content":[{"type":"input_text","text":text}]}))
    };
    let rows = [
        says("user", format!("# AGENTS.md instructions {}", "x".repeat(400 - 25))),
        says("user", "x".repeat(400)),
        item(json!({"type":"function_call","call_id":"c","name":"shell","arguments":"{\"command\":\"ls\"}"})),
        count(1120, 1000, 120),
        count(1120, 1000, 120),
        item(json!({"type":"function_call_output","call_id":"c","output":"x".repeat(400)})),
        says("assistant", "Done".into()),
        count(2400, 1220, 60),
    ];
    let found = read(Agent::Codex, &rows);
    assert_eq!((found.size, found.used(), found.bars.len()), (Some(200_000), 1280, 2));
    assert_eq!((part(&found, Part::Rules), part(&found, Part::Messages)), (100, 140));
    assert_eq!((part(&found, Part::Shell), part(&found, Part::Thinking)), (200, 40));
}

#[test]
fn many_answers_share_a_bar_and_shares_never_take_more_than_there_is() {
    let rows: Vec<_> =
        (1..=130).map(|n| said(&n.to_string(), 0, n * 10, 0, json!({"type":"text","text":""}))).collect();
    let found = read(Agent::Claude, &rows);
    assert_eq!((found.bars.len(), found.bars[0].answer, found.bars.last().unwrap().answer), (44, 3, 130));
    assert_eq!(found.bars.iter().map(|bar| bar.added).sum::<i64>(), found.used());
    let weights = [1, 1, 1, 0, 0, 0, 0, 0, 0];
    assert_eq!(share(2, &weights).iter().sum::<i64>(), 2);
    assert!(share(2, &weights).iter().zip(weights).all(|(n, weight)| *n <= weight));
}
