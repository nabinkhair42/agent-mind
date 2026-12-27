//! What came back from the steps of agents whose rows were only read in public source: Kiro and Antigravity.

use super::*;

/// The steps before one message with whether each opens, and what the opened ones say.
fn opened(store: &Store, owner: &str, text: &str) -> Vec<String> {
    let record = record(&store.conn, owner).unwrap().unwrap();
    let one = |step: &Step| {
        let words = words(std::slice::from_ref(step)).remove(0);
        let output = record.output(&step.id).unwrap();
        assert_eq!(step.opens(), output.is_some(), "{words}");
        output.map_or(words.clone(), |output| format!("{words} -> {:?}", output.text))
    };
    before(store, text).unwrap().iter().map(one).collect()
}

#[test]
fn kiros_steps_open() {
    let (dir, mut store) = setup("kiro-opens");
    let row = |payload: Value| json!({"timestamp":at(1),"payload":payload});
    let call = |id: &str, name: &str, args: Value| {
        row(json!({"type":"tool_call","toolCallId":id,"toolName":name,"args":args}))
    };
    let back = |id: &str, success: Value, content: &str| {
        row(json!({"type":"tool_result","toolCallId":id,"success":success,"content":content}))
    };
    let path = dir.join("sessions").join("0a").join("sess_a").join("messages.jsonl");
    let rows = [
        row(json!({"type":"user","content":"Test it"})),
        call("a", "execute_pwsh", json!({"command":"cargo test"})),
        back("a", json!(false), "left: 1049, password=zebrafish1"),
        call("b", "fs_read", json!({"path":"src/a.rs"})),
        back("b", json!(true), "fn main() {}"),
        row(json!({"type":"sub_agent_start","subSessionId":"s","subAgentName":"reviewer","prompt":"Look"})),
        row(json!({"type":"sub_agent_complete","subSessionId":"s","status":"success","response":"One bug."})),
        call("c", "execute_bash", json!({"command":"sleep 9"})),
        row(json!({"type":"assistant","operationType":"Say","content":"It fails."})),
    ];
    read(&mut store, Agent::Kiro, &path, &rows);
    assert_eq!(
        opened(&store, "session:sess_a", "It fails."),
        [
            "Ran cargo test, failed: left: 1049, password=[secret removed: password] -> Some(\"left: 1049, password=[secret removed: password]\")",
            "Read src/a.rs",
            "Asked Look -> Some(\"One bug.\")",
            "Ran sleep 9 -> None",
        ]
    );

    let row = |kind: &str, content: Value| json!({"version":"v1","kind":kind,"data":{"content":content}});
    let path = dir.join("sessions").join("cli").join("b.jsonl");
    let rows = [
        row("Prompt", json!([{"kind":"text","data":"Count it"}])),
        row(
            "AssistantMessage",
            json!([{"kind":"toolUse","data":{"toolUseId":"1","name":"shell","input":{"command":"ls"}}}]),
        ),
        row(
            "ToolResults",
            json!([{"kind":"toolResult","data":{"toolUseId":"1","content":[{"kind":"json","data":{"stdout":"cart.rs"}}]}}]),
        ),
        row("AssistantMessage", json!([{"kind":"text","data":"Counted."}])),
    ];
    read(&mut store, Agent::Kiro, &path, &rows);
    assert_eq!(opened(&store, "session:b", "Counted."), ["Ran ls -> Some(\"cart.rs\")"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn antigravitys_steps_open_by_their_order() {
    let (dir, mut store) = setup("antigravity-opens");
    let step = |n: i64, source: &str, kind: &str, content: &str| json!({"step_index":n,"source":source,"type":kind,"created_at":at(n),"content":content});
    let calls = |n: i64, calls: Value| {
        let mut row = step(n, "MODEL", "PLANNER_RESPONSE", "");
        row["tool_calls"] = calls;
        row
    };
    let head = "Created At: 2026-01-02T03:04:05Z\nCompleted At: 2026-01-02T03:04:06Z\n";
    let gave = |n: i64, text: &str| step(n, "MODEL", "GENERIC", &format!("{head}{text}"));
    let command = |line: &str| json!({"name":"run_command","args":{"CommandLine":line}});
    let logs = dir.join("antigravity-cli").join("brain").join(A).join(".system_generated").join("logs");
    let rows = [
        step(1, "USER_EXPLICIT", "USER_INPUT", "Test it"),
        calls(
            2,
            json!([command("ls"), {"name":"view_file","args":{"AbsolutePath":"/none/a.rs"}}, command("cat key"), command("sleep 9")]),
        ),
        gave(3, "cart.rs"),
        step(4, "SYSTEM", "SYSTEM_MESSAGE", "text of the program"),
        gave(5, "fn main() {}"),
        gave(6, "password=zebrafish1"),
        calls(7, json!([command("pwd")])),
        gave(8, "/none"),
        step(9, "MODEL", "PLANNER_RESPONSE", "It works."),
    ];
    read(&mut store, Agent::Antigravity, &logs.join("transcript_full.jsonl"), &rows);
    let owner = format!("session:{A}");
    assert_eq!(
        opened(&store, &owner, "It works."),
        [
            "Ran ls -> Some(\"cart.rs\")",
            "Read /none/a.rs",
            "Ran cat key -> Some(\"password=[secret removed: password]\")",
            "Ran sleep 9 -> None",
            "Ran pwd -> Some(\"/none\")",
        ]
    );
    // Another computer can ask for any id.
    let record = record(&store.conn, &owner).unwrap().unwrap();
    for id in ["", "0.0", "5.0", "99999.0", "x", "-1.0"] {
        assert!(record.output(id).unwrap().is_none(), "{id}");
    }
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
