use super::*;
use crate::ingest::Ingester;
use crate::store::Store;
use serde_json::json;

const ID: &str = "00000000-0000-4000-8000-000000000001";

type Sent = (String, Vec<Option<Vec<u8>>>);

fn read(agent: Agent, name: &str, rows: &[Value]) -> (Store, PathBuf, Vec<Sent>) {
    let dir = std::env::temp_dir().join(format!("agentmind-sent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = match agent {
        Agent::Copilot => dir.join(".copilot").join("session-state").join(ID).join("events.jsonl"),
        Agent::Codex => dir.join(".codex").join("sessions").join(format!("rollout-2026-01-31T01-02-03-{ID}.jsonl")),
        _ => dir.join(".claude").join("projects").join("shop").join(format!("{ID}.jsonl")),
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = rows
        .iter()
        .enumerate()
        .map(|(n, row)| {
            let mut row = row.clone();
            row["timestamp"] = json!(format!("2026-01-31T10:00:{n:02}.000Z"));
            format!("{row}\n")
        })
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    Ingester::new().file(&mut store, agent, &path).unwrap();
    let found = sent(&store);
    (store, dir, found)
}

fn sent(store: &Store) -> Vec<Sent> {
    let mut said =
        store.conn.prepare("SELECT rowid, body FROM node WHERE kind = 'message' ORDER BY at, rowid").unwrap();
    let said: Vec<(i64, String)> =
        said.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    let bytes = |picture| match picture {
        Picture::Bytes(bytes) => Some(bytes),
        Picture::File(path) => std::fs::read(path).ok(),
        Picture::Gone => None,
    };
    said.into_iter()
        .map(|(key, body)| {
            let pictures =
                if split(&body).0 > 0 { place(&store.conn, key).unwrap().unwrap().read().unwrap() } else { Vec::new() };
            (body, pictures.into_iter().map(bytes).collect())
        })
        .collect()
}

#[test]
fn a_picture_is_known_by_its_bytes_and_copied_for_the_person_only() {
    let dir = std::env::temp_dir().join(format!("agentmind-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let keep = |bytes: &[u8]| keep(&dir, bytes).map_err(|e| e.to_string());
    let png = b"\x89PNG\r\n\x1a\nrest";
    let path = keep(png).unwrap().unwrap();
    assert!(
        path.ends_with(".png")
            && keep(b"\xff\xd8\xff\xe0").unwrap().unwrap().ends_with(".jpg")
            && keep(b"RIFF1234WEBPVP8 ").unwrap().unwrap().ends_with(".webp")
    );
    assert_eq!([keep(b"BM1234"), keep(b""), keep(b"%PDF-1.7 and more words")], [Ok(None), Ok(None), Ok(None)]);
    assert_eq!(std::fs::read(copy(&dir, &path).unwrap()).unwrap(), png);
    assert_eq!(encoded(&dir, &path).unwrap(), ("image/png", data_encoding::BASE64.encode(png)));
    assert!(copy(&dir, "/etc/passwd").is_none() && encoded(&dir, "../graph.db").is_err());
    let large = std::io::Read::chain(&png[..], std::io::repeat(0).take(LARGEST));
    assert!(super::keep(&dir, large).unwrap_err().to_string().contains("20 MB"));
    #[cfg(unix)]
    for (path, mode) in [(folder(&dir), 0o700), (path.clone().into(), 0o600)] {
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(path).unwrap().permissions()) & 0o777,
            mode
        );
    }

    // Only old copies go, and nothing that somebody else put there.
    let (other, old) =
        (folder(&dir).join("holiday.png"), std::time::SystemTime::now() - KEPT - Duration::from_secs(60));
    std::fs::write(&other, "").unwrap();
    for path in [Path::new(&path), &other] {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
    }
    clean_up(&dir);
    assert!(copy(&dir, &path).is_none() && other.exists() && std::fs::read_dir(folder(&dir)).unwrap().count() == 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_text_for_an_agent_names_copies_and_the_graph_does_not() {
    let [a, b] = ["0", "1"].map(|n| format!("/home/made up/.agentmind/pictures/agentmind-{}.png", n.repeat(32)));
    for words in ["Why?", "", "Two\n\nparts\n", "/review this"] {
        assert_eq!(taken(&with(words, &[a.clone(), b.clone()])), (words.into(), vec![a.clone(), b.clone()]));
        assert_eq!((with(words, &[]), taken(words)), (words.into(), (words.into(), vec![])));
    }
    let skill = crate::skill_note::Named { name: "tidy", file: "/made/up/SKILL.md", has: false };
    let sent = with(&crate::skill_note::add("Use $tidy", &[skill], 30_000), std::slice::from_ref(&a));
    assert!(sent.ends_with("/made/up/SKILL.md"), "{sent}");
    assert_eq!(crate::skill_note::cut(&sent), with("Use $tidy", std::slice::from_ref(&a)));
    let joined =
        format!("{}\n\n{}\n\nEnd", with("One", std::slice::from_ref(&a)), with("Two", std::slice::from_ref(&b)));
    assert_eq!(taken(&joined), ("One\n\nTwo\n\nEnd".into(), vec![a.clone(), b.clone()]));
    assert_eq!(taken(&format!("{}\n\nEnd", with("", std::slice::from_ref(&a)))).0, "End");
    assert_eq!(noted(&joined), "[Picture]\n[Picture]\nOne\n\nTwo\n\nEnd");
    assert_eq!(
        [noted("Picture: /made/up.png"), noted(&with("[Picture]\nWhy?", std::slice::from_ref(&a)))],
        ["Picture: /made/up.png", "[Picture]\n[Picture]\nWhy?"]
    );
    let secret = with("password=zebrafish1", std::slice::from_ref(&a));
    assert_eq!(cleaned(&secret), with("password=[secret removed: password]", std::slice::from_ref(&a)));
    assert_eq!(cleaned(&joined), joined);
    let read = format!("Read {}, then went on", b.replace("made up", "me"));
    assert_eq!(crate::secrets::clean(&read), "Read a picture, then went on");
}

fn title(store: &Store) -> String {
    store.conn.query_row("SELECT label FROM node WHERE kind = 'session'", [], |r| r.get(0)).unwrap()
}

#[test]
fn signs_are_told_from_words() {
    assert_eq!(signed(2, "Why?\n\nTell me."), "[Picture]\n[Picture]\nWhy?\n\nTell me.");
    assert_eq!(split("[Picture]\n[Picture]\nWhy?\n\nTell me."), (2, "Why?\n\nTell me."));
    assert_eq!(
        [signed(1, ""), signed(1, "[Image #1] "), signed(0, "[Image #1]"), signed(1, "[Image #1] red")],
        ["[Picture]", "[Picture]", "[Image #1]", "[Picture]\n[Image #1] red"]
    );
    assert_eq!(
        [words("[Picture]"), words("[Picture]\nWhy?"), words(""), words("[Picture] of a cat")],
        ["Picture", "Why?", "", "[Picture] of a cat"]
    );
}

#[test]
fn pictures_of_claude_code_are_found_again_and_never_stored() {
    let image = |data: &str| json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}});
    let text = |text: &str| json!({"type":"text","text":text});
    let user = |content: Value| json!({"type":"user","message":{"content":content}});
    let rows = [
        user(json!([image("b25l")])),
        user(json!([text("What is this?"), image("dHdv"), image("not base64")])),
        json!({"type":"attachment","attachment":{"type":"queued_command","commandMode":"prompt","prompt":[text("And this?"), image("dGhyZWU=")]}}),
        user(json!([{"type":"tool_result","tool_use_id":"a","content":[image("Zm91cg==")]}])),
        json!({"type":"user","isMeta":true,"message":{"content":[text("[Image: source: /made/up.png]"), image("Zml2ZQ==")]}}),
    ];
    let (mut store, dir, found) = read(Agent::Claude, "claude", &rows);
    let expected = vec![
        ("[Picture]".to_string(), vec![Some(b"one".to_vec())]),
        ("[Picture]\n[Picture]\nWhat is this?".into(), vec![Some(b"two".to_vec()), None]),
        ("[Picture]\nAnd this?".into(), vec![Some(b"three".to_vec())]),
    ];
    assert_eq!(found, expected);
    assert_eq!(title(&store), "Picture");
    // A graph from before it knew pictures gets them when the session is opened, and only once.
    store.conn.execute_batch(
        "DELETE FROM edge WHERE src IN (SELECT id FROM node WHERE body = '[Picture]'); DELETE FROM node WHERE body = '[Picture]';
             UPDATE node SET body = 'What is this?' WHERE body LIKE '%What is this?'; DELETE FROM meta WHERE key = 'pictures';",
    ).unwrap();
    drop(store);
    store = Store::open(&dir.join("graph.db")).unwrap();
    let owner = format!("session:{ID}");
    let notes = steps::unnoted(&store.conn, &owner).unwrap().unwrap().read().unwrap().unwrap();
    assert!(notes.save(&mut store).unwrap());
    assert_eq!(sent(&store), expected);
    assert!(steps::unnoted(&store.conn, &owner).unwrap().is_none());
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_with_two_transcripts_has_its_pictures_from_both() {
    let user = |data: &str| json!({"type":"user","message":{"content":[{"type":"text","text":"Look"},{"type":"image","source":{"type":"base64","data":data}}]}});
    let (mut store, dir, _) = read(Agent::Claude, "twice", &[user("b25l")]);
    // It went on in another folder, below a row that is longer.
    let path = dir.join(".claude").join("projects").join("shop-worktree").join(format!("{ID}.jsonl"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let rows = [json!({"type":"system","content":"a".repeat(300)}), user("dHdv")];
    std::fs::write(
        &path,
        rows.map(|mut row| {
            row["timestamp"] = json!("2026-01-31T11:00:00.000Z");
            format!("{row}\n")
        })
        .concat(),
    )
    .unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    let pictures: Vec<_> = sent(&store).into_iter().map(|(_, pictures)| pictures).collect();
    assert_eq!(pictures, [vec![Some(b"one".to_vec())], vec![Some(b"two".to_vec())]]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_copy_that_a_message_names_is_found_in_the_data_folder_only() {
    let name = |n: &str| format!("agentmind-{}.png", n.repeat(32));
    let lines = with("Why?", &["0", "1"].map(|n| format!("/made/up/pictures/{}", name(n))));
    let (store, dir, found) = read(Agent::Claude, "copies", &[json!({"type":"user","message":{"content":lines}})]);
    assert_eq!(found, [("[Picture]\n[Picture]\nWhy?".to_string(), vec![None, None])]);
    assert_eq!(title(&store), "Why?");
    std::fs::create_dir(folder(&dir)).unwrap();
    std::fs::write(folder(&dir).join(name("1")), "one").unwrap();
    assert_eq!(sent(&store)[0].1, [None, Some(b"one".to_vec())]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pictures_of_codex_and_copilot_are_found_again() {
    let part = |kind: &str, name: &str, value: &str| json!({"type":kind, name:value});
    let user =
        |content: Value| json!({"type":"response_item","payload":{"type":"message","role":"user","content":content}});
    let (store, dir, found) = read(
        Agent::Codex,
        "codex",
        &[
            user(json!([
                part("input_text", "text", "<image name=[Image #1]>"),
                part("input_image", "image_url", "data:image/png;base64,b25l"),
                part("input_text", "text", "</image>"),
                part("input_text", "text", "Why?")
            ])),
            user(json!([part("input_image", "image_url", "https://a.example/a.png")])),
        ],
    );
    assert_eq!(found, [("[Picture]\nWhy?".to_string(), vec![Some(b"one".to_vec())]), ("[Picture]".into(), vec![None])]);
    assert_eq!(title(&store), "Why?");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();

    let file = std::env::temp_dir().join(format!("agentmind-sent-{}.png", std::process::id()));
    std::fs::write(&file, "file").unwrap();
    let user = |content: &str, attachments: Value| json!({"type":"user.message","data":{"content":content,"attachments":attachments}});
    let (store, dir, found) = read(
        Agent::Copilot,
        "copilot",
        &[
            json!({"type":"session.binary_asset","data":{"assetId":"sha256:a","data":"YXNzZXQ=","mimeType":"image/png","type":"image"}}),
            user(
                "Why?",
                json!([{"type":"blob","mimeType":"image/png","assetId":"sha256:a"}, {"type":"blob","mimeType":"image/png","data":"b25l"}, {"type":"file","path":"/made/up.rs"}]),
            ),
            user("", json!([{"type":"file","path":file}, {"type":"file","path":"//evil.example/a.png"}])),
        ],
    );
    assert_eq!(
        found,
        [
            ("[Picture]\n[Picture]\nWhy?".to_string(), vec![Some(b"asset".to_vec()), Some(b"one".to_vec())]),
            ("[Picture]\n[Picture]".into(), vec![Some(b"file".to_vec()), None]),
        ]
    );
    drop(store);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
