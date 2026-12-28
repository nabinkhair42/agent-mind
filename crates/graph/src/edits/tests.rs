use super::*;
use crate::ingest::Ingester;
use crate::store::Store;
use serde_json::json;

const ID: &str = "00000000-0000-4000-8000-000000000002";

fn read(agent: Agent, name: &str, rows: &[Value]) -> Vec<Edited> {
    let dir = std::env::temp_dir().join(format!("agentmind-edits-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = match agent {
        Agent::Codex => dir.join(".codex").join("sessions").join(format!("rollout-2026-01-31T01-02-03-{ID}.jsonl")),
        Agent::Copilot => dir.join(".copilot").join("session-state").join(ID).join("events.jsonl"),
        _ => dir.join(".claude").join("projects").join("shop").join(format!("{ID}.jsonl")),
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    Ingester::new().file(&mut store, agent, &path).unwrap();
    let found = wrote(&store.conn, &[format!("session:{ID}")]).unwrap().read(str::to_string).unwrap();
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
    found
}

fn parts(path: &str, parts: &[(&str, &str)]) -> Edited {
    Edited {
        path: path.into(),
        what: What::Parts(parts.iter().map(|(old, new)| (old.to_string(), new.to_string())).collect()),
    }
}

#[test]
fn edits_of_each_agent_come_from_its_transcript_without_what_failed() {
    let used = |id: &str, name: &str, input: Value| json!({"type":"assistant","timestamp":"2026-01-31T10:00:00Z","message":{"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
    let edit = |old: &str, new: &str| json!({"file_path":"/work/shop/cart.rs","old_string":old,"new_string":new});
    let found = read(
        Agent::Claude,
        "claude",
        &[
            used("a", "Edit", edit("one", "two")),
            used("b", "Edit", edit("two", "three")),
            used("c", "Edit", edit("not there", "x")),
            json!({"type":"user","timestamp":"2026-01-31T10:00:01Z","message":{"content":[{"type":"tool_result","tool_use_id":"c","is_error":true,"content":"no"}]}}),
            used("d", "Write", json!({"file_path":"/work/shop/new.rs","content":"a\nb\n"})),
            used(
                "e",
                "MultiEdit",
                json!({"file_path":"/work/shop/new.rs","edits":[{"old_string":"b","new_string":"c"}]}),
            ),
            used("f", "Read", json!({"file_path":"/work/shop/read.rs"})),
        ],
    );
    assert_eq!(
        found,
        [
            parts("/work/shop/cart.rs", &[("one", "three")]),
            Edited { path: "/work/shop/new.rs".into(), what: What::Whole("a\nc\n".into()) }
        ]
    );

    let patch = "*** Begin Patch\n*** Update File: src/cart.rs\n@@ fn total\n let a = 1;\n-let b = 2;\n+let b = 3;\n@@\n-end\n+END\n*** Add File: b.rs\n+new\n*** Delete File: c.rs\n*** Update File: d.rs\n*** Move to: e.rs\n@@\n-x\n+y\n*** End Patch";
    let call = |id: &str, input: &str| json!({"type":"response_item","timestamp":"2026-01-31T10:00:00Z","payload":{"type":"custom_tool_call","call_id":id,"name":"apply_patch","input":input}});
    let found = read(
        Agent::Codex,
        "codex",
        &[
            call("a", patch),
            call("b", "*** Begin Patch\n*** Add File: bad.rs\n+x\n*** End Patch"),
            json!({"type":"response_item","timestamp":"2026-01-31T10:00:01Z","payload":{"type":"custom_tool_call_output","call_id":"b","output":"Exit code: 1\nno"}}),
        ],
    );
    let whole = |path: &str, what| Edited { path: path.into(), what };
    assert_eq!(
        found,
        [
            parts("src/cart.rs", &[("let a = 1;\nlet b = 2;", "let a = 1;\nlet b = 3;"), ("end", "END")]),
            whole("b.rs", What::Whole("new\n".into())),
            whole("c.rs", What::Deleted),
            parts("d.rs", &[("x", "y")]),
        ]
    );

    let start = |id: &str, name: &str, input: Value| json!({"type":"tool.execution_start","timestamp":"2026-01-31T10:00:00Z","data":{"toolCallId":id,"toolName":name,"arguments":input}});
    let found = read(
        Agent::Copilot,
        "copilot",
        &[
            start("a", "edit", json!({"path":"/work/shop/a.rs","old_str":"1","new_str":"2"})),
            start("b", "create", json!({"path":"/work/shop/b.rs","file_text":"x"})),
            json!({"type":"tool.execution_complete","timestamp":"2026-01-31T10:00:01Z","data":{"toolCallId":"b","success":false}}),
        ],
    );
    assert_eq!(found, [parts("/work/shop/a.rs", &[("1", "2")])]);
}

#[test]
fn what_a_copy_has_from_before_counts_once() {
    let dir = std::env::temp_dir().join(format!("agentmind-edits-copy-{}", std::process::id()));
    let folder = dir.join(".claude").join("projects").join("shop");
    std::fs::create_dir_all(&folder).unwrap();
    let used = |id: &str, old: &str, new: &str| {
        let input = json!({"file_path":"/work/cart.rs","old_string":old,"new_string":new});
        json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":"Edit","input":input}]}})
    };
    let first = format!("{}\n", used("a", "one", "one\ntwo"));
    let paths = ["old", "copy"].map(|name| folder.join(format!("{name}.jsonl")));
    std::fs::write(&paths[0], &first).unwrap();
    std::fs::write(&paths[1], format!("{first}{}\n", used("b", "x", "y"))).unwrap();
    let found = Wrote(paths.map(|path| path.to_str().unwrap().into()).into()).read(str::to_string).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(found, [parts("/work/cart.rs", &[("one", "one\ntwo"), ("x", "y")])]);
}
