use super::*;
use agentmind::live::{Doing, Turn};
use agentmind::steps::Kind;
use serde_json::json;

#[test]
fn an_answer_in_pieces_makes_one_picture() {
    let (mut told, mut turn) = (Told::default(), Turn::default());
    assert_eq!(told.row(&json!({ "kind": "word", "text": "Calculating…" })), [Did::Word("Calculating…".into())]);
    let mut take = |row: Value| {
        told.row(&row).into_iter().for_each(|did| turn.take(did, 100));
        let live = turn.live(100);
        (live.doing, live.thought, live.words)
    };
    take(json!({ "kind": "rested" }));
    assert_eq!(take(json!({ "kind": "began", "turn": "t1" })).0, Some(Doing::Works));
    take(json!({ "kind": "step", "step": 0 }));
    take(json!({ "kind": "thinking", "index": 0, "text": "I look " }));
    assert_eq!(
        take(json!({ "kind": "thinking", "index": 0, "text": "first.\n" })),
        (Some(Doing::Thinks(String::new())), "I look first.".into(), vec![])
    );
    take(json!({ "kind": "text", "index": 1, "text": "One\n" }));
    assert_eq!(take(json!({ "kind": "text", "index": 1, "text": "Two\n" })).2, ["One\nTwo"]);
    assert_eq!(
        take(json!({ "kind": "tool", "index": 2, "id": "t", "name": "Read" })).0,
        Some(Doing::Uses(Kind::Read, String::new()))
    );
    take(json!({ "kind": "input", "index": 2, "json": r#"{"file_path":"/shop/"# }));
    take(json!({ "kind": "input", "index": 2, "json": r#"cart.rs"}"# }));
    assert_eq!(take(json!({ "kind": "stop" })).0, Some(Doing::Uses(Kind::Read, "cart.rs".into())));
    assert_eq!(take(json!({ "kind": "step", "step": 1 })).0, Some(Doing::Works));
    // The same place in the next answer is another text.
    assert_eq!(take(json!({ "kind": "text", "index": 1, "text": "Three\n" })).2, ["One\nTwo", "Three"]);
    assert_eq!(take(json!({ "kind": "over" })).0, None);
}

#[test]
fn a_page_hears_the_child_while_it_is_open_and_nobody_else() {
    let data = std::env::temp_dir().join(format!("agentmind-claude-live-{}", std::process::id()));
    std::fs::create_dir_all(data.join("claude")).unwrap();
    assert!(!listen(&data, "s1", &mut |_| true).unwrap(), "without the mod there is no stream");
    // The session was just started again, and its mod comes a moment after the page began to listen.
    let alive = signal(&data, "s1", "alive");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        std::fs::write(alive, "").unwrap();
    });
    let page = Page::new(signal(&data, "s1", "live"));
    // One that was killed left its file, and somebody else listens there now.
    let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    std::fs::write(&page.file, format!("{} a b", other.local_addr().unwrap())).unwrap();
    let stranger = std::thread::spawn(move || {
        let mut stream = other.accept().unwrap().0;
        stream.write_all(b"hello\n").unwrap();
        let mut heard = Vec::new();
        let _ = stream.read_to_end(&mut heard);
        heard
    });
    assert_eq!(page.look(), None);
    assert_eq!(stranger.join().unwrap(), b"");

    let child = page.clone();
    let (said, says) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while said.send(child.look()).is_ok() {
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let mut heard = Vec::new();
    let went = listen(&data, "s1", &mut |did| {
        if says.try_iter().any(|word| word == Some("live")) {
            for row in [
                json!({ "kind": "text", "index": 0, "text": "of another page" }),
                json!({ "kind": "rested" }),
                json!({ "kind": "began", "at": 5000 }),
            ] {
                page.pass(row.to_string().as_bytes());
            }
        }
        heard.extend(did);
        heard.len() < 2
    });
    assert!(went.unwrap());
    assert_eq!((heard.remove(0).0, heard.remove(0)), (Did::Rested, (Did::Began, 5)));
    assert!(!page.file.exists());
    assert!(std::iter::from_fn(|| says.recv_timeout(LIMIT).ok()).take(500).any(|word| word == Some("quiet")));
    drop(says);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn two_pages_of_one_session_hear_the_same() {
    let file = std::env::temp_dir().join(format!("agentmind-door-{}.live", std::process::id()));
    std::fs::write(&file, "127.0.0.1:1 left behind").unwrap();
    let child = Page::new(file.clone());
    let opens = || {
        let door = Door::open(file.clone()).unwrap();
        let looks = child.clone();
        let look = std::thread::spawn(move || looks.look());
        let stream = std::iter::from_fn(|| Some(door.answer().unwrap())).flatten().next().unwrap();
        assert_eq!(look.join().unwrap(), Some("live"), "then the mod tells all again");
        (door, stream)
    };
    let (mut first, mut second) = (opens(), opens());
    child.pass(b"one");
    assert_eq!([&mut first, &mut second].map(|(_, stream)| line(stream).unwrap()), ["one", "one"]);
    drop(first);
    assert_eq!(child.look(), None, "the second one still listens");
    child.pass(b"two");
    assert_eq!(line(&mut second.1).unwrap(), "two");
    drop(second);
    assert_eq!(child.look(), Some("quiet"));
    assert!(!file.exists());
}
