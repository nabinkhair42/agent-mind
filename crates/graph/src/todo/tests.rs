use super::*;
use serde_json::json;

fn read(agent: Agent, rows: &[Value]) -> String {
    let mut list = List::default();
    for row in rows {
        list.row(agent, row);
    }
    let sign = |state: &State| match state {
        State::Open => "-",
        State::Now => ">",
        State::Done => "x",
    };
    list.all.iter().map(|todo| format!("{}{}", sign(&todo.state), todo.text)).collect::<Vec<_>>().join(" ")
}

#[test]
fn the_list_of_each_agent_says_what_is_open() {
    let uses = |id: &str, name: &str, input: Value| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
    let back = |id: &str, text: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":text}]}});
    let list = json!([{"content":"Tests","status":"completed"},{"content":"Docs","status":"in_progress"},{"content":"Ship","status":"pending"}]);
    assert_eq!(
        read(
            Agent::Claude,
            &[uses("a", "TodoWrite", json!({"todos":[]})), uses("b", "TodoWrite", json!({"todos":list}))]
        ),
        "xTests >Docs -Ship"
    );
    let rows = [
        uses("a", "TaskCreate", json!({"subject":"Tests"})),
        uses("b", "TaskCreate", json!({"subject":"Docs"})),
        back("b", "Task #2 created successfully: Docs"),
        back("a", "Task #1 created successfully: Tests"),
        uses("c", "TaskUpdate", json!({"taskId":"1","status":"completed"})),
        uses("d", "TaskUpdate", json!({"taskId":"2","status":"in_progress"})),
        uses("e", "TaskUpdate", json!({"taskId":"9","status":"completed"})),
        json!({"type":"assistant","isSidechain":true,"message":{"content":[{"type":"tool_use","id":"f","name":"TodoWrite","input":{"todos":[]}}]}}),
    ];
    assert_eq!(read(Agent::Claude, &rows), "xTests >Docs");
    // The app of Claude Code.
    let plan = |input: Value| uses("p", "mcp__ccd_turn__update_plan", input);
    let first = plan(
        json!({"intro":"Then","items":[{"content":"Tests","status":"in_progress"},{"content":"Docs","status":"pending"},{"content":"Ship","status":"pending"}]}),
    );
    assert_eq!(read(Agent::Claude, &[first.clone(), plan(json!({"advance":true}))]), "xTests >Docs -Ship");
    assert_eq!(read(Agent::Claude, &[first.clone(), plan(json!({"done":[1,2],"start":3}))]), "xTests xDocs >Ship");
    assert_eq!(read(Agent::Claude, &[first, plan(json!({"done":[0,3,9],"start":0}))]), ">Tests -Docs xShip");
    assert_eq!(
        as_text(&from_text("- [x] Tests\n- [~] Docs\nand\n- [ ] Ship")),
        "- [x] Tests\n- [~] Docs\n- [ ] Ship\n"
    );
    let used = |text: &str| Step::new(Kind::Used, text);
    assert!(changed(&used("ccd_turn update_plan")) && changed(&used("TodoWrite")) && ends(&used("ccd_turn wrap_up")));
    assert!(!changed(&used("linear update_plan")) && !ends(&used("wrap_up")));
    let plan = json!({"plan":[{"step":"Tests","status":"completed"},{"step":"Docs","status":"pending"}]}).to_string();
    assert_eq!(
        read(
            Agent::Codex,
            &[json!({"type":"response_item","payload":{"type":"function_call","name":"update_plan","arguments":plan}})]
        ),
        "xTests -Docs"
    );
    let copilot =
        |input: Value| json!({"type":"tool.execution_start","data":{"toolName":"update_todo","arguments":input}});
    assert_eq!(read(Agent::Copilot, &[copilot(json!({"todos":"- [x] Tests\n- [ ] Docs"}))]), "xTests -Docs");
    assert_eq!(
        read(
            Agent::Codex,
            &[
                json!({"type":"response_item","payload":{"type":"message","content":[{"text":"update_plan"}]}}),
                Value::Null
            ]
        ),
        ""
    );
}
