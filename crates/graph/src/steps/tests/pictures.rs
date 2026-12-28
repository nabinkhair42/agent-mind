use super::*;
use crate::opencode;
use crate::pictures::{Picture, returned};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmade up";

fn found(store: &Store, step: &str) -> Vec<Option<Vec<u8>>> {
    let record = record(&store.conn, &format!("session:{A}")).unwrap().unwrap();
    let bytes = |one| if let Picture::Bytes(bytes) = one { Some(bytes) } else { None };
    record.pictures(step).unwrap().into_iter().map(bytes).collect()
}

/// The steps before the answer: their words, how many pictures each has, and whether it opens.
fn steps(store: &Store) -> Vec<(String, usize, bool)> {
    let steps = before(store, "Done.").unwrap();
    words(&steps).into_iter().zip(steps).map(|(words, step)| (words, step.pictures, step.opens())).collect()
}

#[test]
fn a_picture_that_came_back_is_read_when_somebody_looks_and_no_address_is_opened() {
    let (dir, mut store) = setup("came-back");
    let png = data_encoding::BASE64.encode(PNG);
    let image = |source: Value| json!({"type":"image","source":source});
    let row = |role: &str, part: Value| json!({"type":role,"timestamp":at(1),"message":{"content":[part]}});
    let used = |id: &str, name: &str, input: Value| {
        row("assistant", json!({"type":"tool_use","id":id,"name":name,"input":input}))
    };
    let back = |id: &str, content: Value| row("user", json!({"type":"tool_result","tool_use_id":id,"content":content}));
    let rows = [
        row("user", json!({"type":"text","text":"Go"})),
        used("a", "Read", json!({"file_path":"/none/shot.png"})),
        back("a", json!([image(json!({"type":"base64","data":png}))])),
        used("b", "mcp__shop__look", json!({})),
        back(
            "b",
            json!([{"type":"text","text":"The page"}, image(json!({"data":png})), image(json!({"type":"url","url":"https://a.example/b.png"})), image(json!({"data":"bm8gcGljdHVyZQ=="}))]),
        ),
        used("c", "Read", json!({"file_path":"/none/a.rs"})),
        back("c", json!("fn main() {}")),
        row("assistant", json!({"type":"text","text":"Done."})),
        used("d", "Read", json!({"file_path":"/none/last.png"})),
        back("d", json!([image(json!({"data":png}))])),
    ];
    read(&mut store, Agent::Claude, &dir.join(format!("projects/s/{A}.jsonl")), &rows);
    assert_eq!(
        steps(&store),
        [
            ("Read /none/shot.png, 0".into(), 1, true),
            ("Used shop look, 0".into(), 3, true),
            ("Read /none/a.rs, 0".into(), 0, false)
        ]
    );
    assert_eq!(found(&store, "a"), [Some(PNG.to_vec())]);
    assert_eq!(found(&store, "b"), [Some(PNG.to_vec()), None, None]);
    assert!(found(&store, "c").is_empty());
    let record = record(&store.conn, &format!("session:{A}")).unwrap().unwrap();
    let says = |id: &str| record.output(id).unwrap().map(|output| (output.text.unwrap(), output.pictures));
    assert_eq!([says("a"), says("b"), says("c")], [Some(("".into(), 1)), Some(("The page".into(), 3)), None]);
    assert!(column(&store, "SELECT body FROM node").iter().all(|body| !body.contains(&png)));
    // The whole conversation in one go says the same, and also what came after the last message.
    let ids = column(&store, "SELECT id FROM node WHERE kind = 'message' ORDER BY at, rowid");
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let all = shots(&store.conn, &format!("session:{A}")).unwrap().unwrap().read(&ids).unwrap();
    assert_eq!(all, [vec![], vec![("a".into(), 1), ("b".into(), 3)], vec![("d".into(), 1)]]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn codex_has_them_in_two_forms() {
    let (dir, mut store) = setup("came-back-codex");
    let png = data_encoding::BASE64.encode(PNG);
    let row = |kind: &str, payload: Value| json!({"type":kind,"timestamp":at(1),"payload":payload});
    let rows = [
        row("response_item", json!({"type":"message","role":"user","content":[{"text":"Go"}]})),
        row(
            "response_item",
            json!({"type":"function_call","name":"view_image","call_id":"a","arguments":"{\"path\":\"a.png\"}"}),
        ),
        row(
            "response_item",
            json!({"type":"function_call_output","call_id":"a","output":[{"type":"input_image","image_url":format!("data:image/png;base64,{png}")}]}),
        ),
        row(
            "event_msg",
            json!({"type":"item_completed","item":{"id":"b","type":"McpToolCall","server":"shop","tool":"look","result":{"content":[{"type":"image","data":png,"mimeType":"image/png"}]}}}),
        ),
        row(
            "response_item",
            json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done."}]}),
        ),
    ];
    read(&mut store, Agent::Codex, &dir.join(format!("sessions/rollout-2026-01-02T03-04-05-{A}.jsonl")), &rows);
    assert_eq!(steps(&store).iter().map(|(_, count, opens)| (*count, *opens)).collect::<Vec<_>>(), [(1, true); 2]);
    assert_eq!([found(&store, "a"), found(&store, "b")], [[Some(PNG.to_vec())], [Some(PNG.to_vec())]]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn opencode_has_them_in_a_list_for_each_version() {
    let new = json!({"content":[{"type":"text","text":"a"},{"type":"file","mime":"image/png","uri":"data:image/png;base64,b25l"},{"type":"file","mime":"text/plain","uri":"data:,a"}]});
    let old = json!({"output":"a","attachments":[{"type":"file","mime":"image/png","url":"file:///made/up.png"}]});
    let all = |state: &Value| returned(&opencode::given(state)).map(String::from).collect::<Vec<_>>();
    assert_eq!([all(&new), all(&old)], [["data:image/png;base64,b25l"], [""]]);
}
