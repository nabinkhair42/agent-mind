use super::*;
use serde_json::json;
use std::fs;
use std::io::Write;

#[test]
fn a_command_in_the_background_is_followed_to_its_end() {
    let dir = std::env::temp_dir().join(format!("agentmind-background-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("tasks")).unwrap();
    let path = dir.join("a.jsonl");
    let file = |id: &str| dir.join("tasks").join(format!("{id}.output")).to_string_lossy().into_owned();
    let add = |second: u32, mut row: Value| {
        row["timestamp"] = json!(format!("2026-01-02T12:00:{second:02}.000Z"));
        let mut to = fs::OpenOptions::new().append(true).create(true).open(&path).unwrap();
        to.write_all(format!("{row}\n").as_bytes()).unwrap();
    };
    let begins = |second: u32, id: &str, about: &str, came: Value| {
        let input = json!({ "command": format!("make {id}\n"), "description": about });
        let call = json!({ "type": "tool_use", "id": format!("call-{id}"), "name": "Bash", "input": input });
        add(second, json!({ "type": "assistant", "message": { "content": [call] } }));
        let back = json!({ "type": "tool_result", "tool_use_id": format!("call-{id}"), "content": "Running" });
        add(second + 1, json!({ "type": "user", "message": { "content": [back] }, "toolUseResult": came }));
    };
    let ends = |id: &str, status: &str, summary: &str| {
        format!(
            "<task-notification>\n<task-id>{id}</task-id>\n<status>{status}</status>\n<summary>{summary}</summary>\n</task-notification>"
        )
    };
    begins(1, "one", "Run the tests", json!({ "backgroundTaskId": "one", "backgroundOutputPath": file("one") }));
    begins(3, "quick", "List the files", json!({ "stdout": "" }));
    begins(5, "two", "", json!({ "backgroundTaskId": "two", "backgroundOutputPath": "/etc/passwd" }));
    let mut tasks = Tasks::default();
    let start = seconds("2026-01-02T12:00:00.000Z").unwrap();
    let mut look = |since: Option<i64>| {
        let all = tasks.read(Agent::Claude, &path, since).unwrap();
        let told = all.iter().map(|t| (t.name.clone(), t.state, t.ended.map(|ended| ended - t.began), t.code));
        (told.collect::<Vec<_>>(), all)
    };
    let runs = |name: &str, state| (name.to_string(), state, None, None);
    assert_eq!(look(Some(start)).0, [runs("make two", State::Runs), runs("Run the tests", State::Runs)]);
    assert_eq!(look(None).0[0], runs("make two", State::Unknown), "nobody has the session open");
    assert_eq!(look(Some(start + 3)).0[1].1, State::Unknown, "it was opened again after that one began");

    let failed = ends("one", "failed", r#"Background command "Run the tests" failed with exit code 101"#);
    add(21, json!({ "type": "queue-operation", "operation": "enqueue", "content": failed }));
    add(40, json!({ "type": "user", "origin": { "kind": "task-notification" }, "message": { "content": failed } }));
    // A person can write such words too.
    add(41, json!({ "type": "user", "message": { "content": ends("two", "completed", "") } }));
    let (told, all) = look(Some(start));
    assert_eq!(told, [runs("make two", State::Runs), ("Run the tests".into(), State::Failed, Some(20), Some(101))]);
    fs::write(file("one"), "first\ncargo test\nTOKEN=ghp_0123456789abcdefghijABCDEFGHIJ012345\n").unwrap();
    let output = all[1].output();
    assert_eq!((&*output.asked, output.cut), ("make one", 0));
    let text = output.text.unwrap();
    assert!(text.starts_with("first\ncargo test\n") && !text.contains("ghp_0123"), "{text}");
    assert_eq!(all[0].output().text, None, "that is no file of a task");
    // Only its end is read, which begins in the middle of a secret here.
    let end = "brafish1 in one line\nDone\n";
    let long = format!("password=ze{end}{}", "x\r".repeat((LONGEST_OUTPUT - end.len()) / 2));
    fs::write(file("one"), long).unwrap();
    assert!(!all[1].output().text.unwrap().contains("brafish1"));

    let stop = json!({ "type": "tool_use", "id": "s", "name": "TaskStop", "input": { "task_id": "two" } });
    add(45, json!({ "type": "assistant", "message": { "content": [stop] } }));
    assert_eq!(look(Some(start)).0[0], ("make two".into(), State::Stopped, Some(40), None));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_shell_of_copilot_is_followed_to_its_exit_code() {
    let path = std::env::temp_dir().join(format!("agentmind-shells-{}.jsonl", std::process::id()));
    let row = |second: u32, kind: &str, data: Value| {
        format!(
            "{}\n",
            json!({ "type": kind, "timestamp": format!("2026-01-02T12:00:{second:02}.000Z"), "data": data })
        )
    };
    let starts = |second: u32, call: &str, tool: &str, input: Value| {
        row(second, "tool.execution_start", json!({ "toolCallId": call, "toolName": tool, "arguments": input }))
    };
    let comes = |second: u32, call: &str, text: &str| {
        row(
            second,
            "tool.execution_complete",
            json!({ "toolCallId": call, "success": true, "result": { "content": text } }),
        )
    };
    let rows = [
        starts(
            1,
            "a",
            "bash",
            json!({ "command": "npm run dev", "description": "Serve", "mode": "async", "shellId": "dev" }),
        ),
        comes(2, "a", "<command started in background with shellId: dev>"),
        starts(3, "b", "bash", json!({ "command": "ls", "mode": "sync" })),
        comes(4, "b", "cart.rs"),
        starts(5, "c", "bash", json!({ "command": "npm test", "mode": "async" })),
        comes(6, "c", "<command started in background with shellId: 7>"),
        starts(7, "d", "read_bash", json!({ "shellId": "7" })),
        comes(8, "d", "2 failed"),
        row(9, "system.notification", json!({ "kind": { "type": "shell_completed", "shellId": "7", "exitCode": 3 } })),
    ];
    fs::write(&path, rows.concat()).unwrap();
    let all = Tasks::default().read(Agent::Copilot, &path, Some(0)).unwrap();
    let told: Vec<_> = all.iter().map(|task| (task.name.as_str(), task.state, task.code)).collect();
    assert_eq!(told, [("npm test", State::Failed, Some(3)), ("Serve", State::Runs, None)]);
    assert_eq!((all[0].output().text.as_deref(), all[1].output().text), (Some("2 failed"), None));
    assert!(!all[1].stays.is_empty(), "nothing ends it from here");
    fs::remove_file(path).unwrap();
}
