use super::*;
use agentmind::live::{Doing, Turn};
use agentmind::steps::Kind;
use serde_json::json;
use std::io::Write;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

fn event(kind: &str, mut data: Value) -> Value {
    data["sessionID"] = data["sessionID"].as_str().unwrap_or("ses_a").into();
    json!({ "type": kind, "created": now() * 1000, "data": data })
}

/// A stand-in server. A turn runs there already: a thought and words whose beginnings nobody heard.
fn serve(name: &str, events: Vec<Value>) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-live-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::fs::write(dir.join("service.json"), json!({ "url": url, "password": "quokka-77" }).to_string()).unwrap();
    let asked = Arc::new(AtomicU32::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (events, asked) = (events.clone(), asked.clone());
            std::thread::spawn(move || {
                let mut stream = BufReader::new(stream);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    stream.read_line(&mut head).unwrap();
                }
                let stream = stream.get_mut();
                if head.starts_with("GET /api/event ") {
                    write!(stream, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
                    let first = json!({ "type": "server.connected", "data": {} });
                    let all = [first]
                        .iter()
                        .chain(&events)
                        .map(|event| format!("data: {event}\n\n: heartbeat\n\n"))
                        .collect::<String>();
                    // A piece can end anywhere, also in the middle of an event.
                    for piece in all.as_bytes().chunks(100) {
                        write!(stream, "{:x}\r\n{}\r\n", piece.len(), String::from_utf8_lossy(piece)).unwrap();
                    }
                    // It stays open and silent.
                    return std::mem::forget(stream.try_clone().unwrap());
                }
                let words = ["I", "I looked"][(asked.load(Ordering::Relaxed) as usize).min(1)];
                let answer = match () {
                    _ if head.contains("/active ") => json!({ "data": { "ses_a": {} } }),
                    _ if head.contains("&type=idle ") => json!({ "data": [{ "type": "idle", "id": "i0" }] }),
                    _ if head.contains("/message?") => {
                        asked.fetch_add(1, Ordering::Relaxed);
                        json!({ "data": [
                            { "type": "assistant", "id": "m1", "time": { "created": 6000 }, "content": [
                                { "type": "reasoning", "text": "", "time": { "created": 6000 } }, { "type": "text", "text": words },
                                { "type": "tool", "id": "c1", "name": "read", "state": { "status": "running", "input": { "filePath": "/shop/cart.rs" } } } ] },
                            { "type": "user", "id": "m0", "time": { "created": 5000 } },
                            { "type": "idle", "time": { "created": 4000 } },
                            { "type": "user", "time": { "created": 3000 } },
                        ] })
                    }
                    _ => json!({ "data": [] }),
                }
                .to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
            });
        }
    });
    dir
}

#[test]
fn a_page_joins_in_the_middle_of_a_turn_and_misses_nothing() {
    let part =
        |ordinal: u32, name: &str, text: &str| json!({ "assistantMessageID": "m1", "ordinal": ordinal, name: text });
    let dir = serve(
        "joins",
        vec![
            // The rest of a thought and of words: neither can be shown without its beginning.
            event("session.reasoning.delta", part(0, "delta", "a1B2a1B2 is the key")),
            event("session.text.delta", part(0, "delta", "ked")),
            event(
                "session.text.delta",
                json!({ "sessionID": "ses_b", "assistantMessageID": "m1", "ordinal": 0, "delta": "of another session" }),
            ),
        ],
    );
    assert!(!listen(&dir.join("no"), "ses_a", &mut |_| true).unwrap(), "without a server there is no stream");
    let (mut turn, mut all, mut silent) = (Turn::default(), Vec::new(), 0);
    let left = listen(&dir, "ses_a", &mut |did| {
        match did {
            Some((did, at)) => {
                all.push(did.clone());
                turn.take(did, at);
            }
            None => silent += 1,
        }
        silent < 4
    });
    assert!(left.unwrap());
    let live = turn.live(now());
    assert_eq!(
        (&all[0], live.since, live.doing),
        (&Did::Rested, Some(5), Some(Doing::Uses(Kind::Read, "cart.rs".into())))
    );
    assert_eq!(live.turn.as_deref(), Some("i0"), "the turn after that one");
    assert!(!format!("{all:?}").contains("a1B2") && !format!("{all:?}").contains("another"), "{all:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn events_make_the_picture() {
    let part = |name: &str, text: &str| json!({ "assistantMessageID": "m2", "ordinal": 0, name: text });
    let mut told = Session { id: "ses_a".into(), ..Session::default() };
    let mut turn = Turn::default();
    let thinks = |title: &str| Some(Doing::Thinks(title.into()));
    let steps = [
        (event("session.execution.started", json!({})), Some(Doing::Works), ""),
        (event("session.reasoning.started", part("x", "")), thinks(""), ""),
        (event("session.reasoning.delta", part("delta", "**Counting apples**\n\n")), thinks("Counting apples"), ""),
        (event("session.text.started", part("x", "")), Some(Doing::Works), ""),
        (event("session.text.delta", part("delta", "There are three")), Some(Doing::Works), "There are"),
        (event("session.reasoning.ended", part("text", "**Counting apples**")), Some(Doing::Works), "There are"),
        (event("session.text.ended", part("text", "There are three.")), Some(Doing::Works), "There are three."),
        (
            event("session.tool.input.started", json!({ "id": "c", "name": "bash" })),
            Some(Doing::Uses(Kind::Ran, String::new())),
            "There are three.",
        ),
        (
            event("session.tool.called", json!({ "id": "c", "input": { "command": "ls" } })),
            Some(Doing::Uses(Kind::Ran, "ls".into())),
            "There are three.",
        ),
        (
            event(
                "permission.asked",
                json!({ "id": "p", "action": "external_directory", "resources": ["/other/*"], "source": { "type": "tool", "id": "c" } }),
            ),
            Some(Doing::Asks),
            "There are three.",
        ),
        (
            event("permission.replied", json!({ "requestID": "p" })),
            Some(Doing::Uses(Kind::Ran, "ls".into())),
            "There are three.",
        ),
        (event("session.tool.success", json!({ "id": "c" })), Some(Doing::Works), "There are three."),
        (
            event("form.created", json!({ "form": { "id": "f", "sessionID": "ses_a" } })),
            Some(Doing::Asks),
            "There are three.",
        ),
        (event("form.cancelled", json!({ "id": "f" })), Some(Doing::Works), "There are three."),
        (event("session.execution.interrupted", json!({})), None, "There are three."),
    ];
    for (event, doing, words) in steps {
        told.event(&event).into_iter().for_each(|(did, at)| turn.take(did, at));
        let live = turn.live(now());
        assert_eq!((live.doing, live.words.concat().as_str()), (doing, words), "{event}");
        let wants = live.permission.filter(|asked| asked.open).map(|asked| (asked.open, asked.kind, asked.text));
        assert_eq!(
            wants,
            (event["type"] == "permission.asked").then(|| (true, Kind::Ran, "ls\nexternal_directory: /other/*".into())),
            "all that it may do then"
        );
    }
}

/// What the real OpenCode 2.6.7 told in `examples/real_opencode`, without anything private.
fn real(name: &str) -> Vec<Did> {
    let file = format!("{}/tests/real/opencode-2.6.7/{name}.jsonl", env!("CARGO_MANIFEST_DIR"));
    let mut session = Session { id: "ses_1".into(), ..Session::default() };
    let rows = std::fs::read_to_string(file).unwrap();
    rows.lines().flat_map(|row| session.event(&serde_json::from_str(row).unwrap())).map(|(did, _)| did).collect()
}

#[test]
fn what_the_real_opencode_says_is_understood() {
    let turns = |all: &[Did]| [Did::Began, Did::Over].map(|one| all.iter().filter(|did| **did == one).count());
    for (name, count) in [
        ("start", 2),
        ("stop", 3),
        ("allow", 1),
        ("deny", 1),
        ("question", 2),
        ("error", 1),
        ("credit", 1),
        ("offline", 1),
    ] {
        assert_eq!(turns(&real(name)), [count, count], "{name}");
    }
    assert!(real("start").contains(&Did::Says { id: "text/msg_1/0".into(), text: "ready 0 ".into(), more: false }));
    let stopped = real("stop");
    assert!(stopped.iter().any(|did| matches!(did, Did::Uses { about, .. } if about == "sleep 50")));
    assert!(
        stopped
            .iter()
            .any(|did| matches!(did, Did::Fails { output, .. } if output.contains("interrupted by the user")))
    );
    for (name, open, asked) in
        [("allow", true, "touch yes.txt"), ("deny", true, "touch no.txt"), ("question", false, "Which unit?")]
    {
        let all = real(name);
        let wants = all.iter().find_map(|did| if let Did::Wants(asked) = did { Some(asked) } else { None }).unwrap();
        assert!(wants.answerable() && wants.open == open && wants.text.contains(asked), "{name}: {wants:?}");
        assert!(all.contains(&Did::Ends(wants.id.clone())), "{name}");
    }
    assert!(real("offline").contains(&Did::Word("No answer from the model, try 3".into())));
}
