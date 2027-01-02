mod unsure;

use super::*;
use crate::Sent;
use agentmind::live::Said;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::Arc;

fn send(folder: &Path, session: &str, key: &str, text: &str, now: bool, pictures: &[Sent], choice: &Choice) -> Res<()> {
    super::send(folder, session, &Words { key, text, now, pictures, choice }, &|| Err("it runs".into()))
}

#[test]
fn answers_are_read_plain_and_chunked() {
    let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
    assert_eq!(parse(plain).unwrap(), (200, b"{}".to_vec()));
    let chunked = b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n2\r\n\"}\r\n0\r\n\r\n";
    assert_eq!(parse(chunked).unwrap(), (404, b"{\"a\"}".to_vec()));
    assert!(parse(b"nonsense").is_none());
    let endless = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n{}\r\n";
    assert_eq!(parse(endless).unwrap(), (200, Vec::new()));
}

/// A stand-in server and its service file. `answer` gets the first line and the body, and gives None to break the
/// connection.
fn serve(name: &str, answer: impl Fn(&str, &str) -> Option<(u16, Value)> + Send + 'static) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::fs::write(dir.join("service.json"), json!({ "url": url, "password": "quokka-77" }).to_string()).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = BufReader::new(stream);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                stream.read_line(&mut head).unwrap();
            }
            let length: usize =
                head.lines().find_map(|l| l.strip_prefix("Content-Length: ")?.parse().ok()).unwrap_or(0);
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let expected = format!("Authorization: Basic {}", data_encoding::BASE64.encode(b"opencode:quokka-77"));
            let answer = match head.contains(&expected) {
                true => answer(head.lines().next().unwrap(), &String::from_utf8_lossy(&body)),
                false => Some((401, json!({ "message": "no" }))),
            };
            let Some((status, answer)) = answer else { continue };
            let answer = answer.to_string();
            // The client may have hung up on an answer that is too large.
            let _ = write!(
                stream.get_mut(),
                "HTTP/1.1 {status} Made up\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    dir
}

#[test]
fn a_name_and_the_archive_go_to_its_server_by_patch() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let dir = serve("patch", move |line, body| {
        log.lock().unwrap().push(format!("{line}|{body}"));
        Some(if line.contains("ses_a") { (204, json!({})) } else { (404, json!({ "message": "made up" })) })
    });
    update(&dir, "ses_a", json!({ "title": "Tidy" })).unwrap();
    update(&dir, "ses_a", json!({ "archived": false })).unwrap();
    let error = update(&dir, "ses_none", json!({ "archived": true })).unwrap_err().to_string();
    assert!(error.contains("404") && error.contains("made up"), "{error}");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0], r#"PATCH /api/session/ses_a HTTP/1.1|{"title":"Tidy"}"#);
    assert_eq!(seen[1], r#"PATCH /api/session/ses_a HTTP/1.1|{"archived":false}"#);
    std::fs::remove_file(dir.join("service.json")).unwrap();
    assert_eq!(update(&dir, "ses_a", json!({})).unwrap_err().to_string(), OFF, "no server is started for it");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

fn one(id: &str) -> Value {
    json!({ "data": [{ "id": id, "time": { "updated": now() }, "location": { "directory": "/w" } }] })
}

#[test]
fn sessions_come_from_the_server_and_follow_ups_are_queued_there() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("list", move |line, body| {
        log.lock().unwrap().push(format!("{line} {body}"));
        Some(match () {
            _ if line.starts_with("GET /api/session?") => (
                200,
                json!({ "data": [
                { "id": "ses_a", "time": { "updated": now() }, "location": { "directory": "/w" } },
                { "id": "ses_old", "time": { "updated": 1 }, "location": { "directory": "/o" } },
                { "id": "ses_child", "parentID": "ses_a", "time": { "updated": now() } },
                { "id": "ses_grandchild", "parentID": "ses_child", "time": { "updated": now() } },
                { "id": "ses_asks", "time": { "updated": now() }, "location": { "directory": "/q" } },
                { "id": "ses_busy", "time": { "updated": 1 }, "location": { "directory": "/b" } } ] }),
            ),
            _ if line.starts_with("GET /api/session/active") => {
                (200, json!({ "data": { "ses_busy": {}, "ses_grandchild": {}, "ses_asks": {} } }))
            }
            _ if line.starts_with("GET /api/session/ses_grandchild/permission ") => {
                (200, json!({ "data": [{ "id": "per_1" }] }))
            }
            _ if line.starts_with("GET /api/session/ses_asks/form ") => (200, json!({ "data": [{ "id": "frm_1" }] })),
            _ if line.contains("/permission ") || line.contains("/form ") => (200, json!({ "data": [] })),
            _ if line.starts_with("POST /api/session/ses_a/prompt") => (200, json!({})),
            _ => (404, json!({ "name": "SessionNotFoundError" })),
        })
    });
    let service = std::fs::read_to_string(dir.join("service.json")).unwrap();
    std::fs::write(dir.join("service.json"), service.replace("quokka-77", "wrong")).unwrap();
    assert!(sessions(&dir, &[]).is_err(), "a refused list is no list");
    let error = send(&dir, "ses_a", "k", "hi", false, &[], &Choice::default()).unwrap_err().to_string();
    assert!(error.contains("401") && !error.contains("wrong"), "{error}");

    std::fs::write(dir.join("service.json"), service).unwrap();
    let listed = |finished: &[&str]| {
        let finished: Vec<_> = finished.iter().map(|id| (id.to_string(), "/kept".to_string())).collect();
        let mut got: Vec<_> =
            sessions(&dir, &finished).unwrap().into_iter().map(|s| (s.session, s.cwd, s.busy, s.needs_you)).collect();
        got.sort();
        got
    };
    let finished: Vec<_> =
        listed(&["ses_old", "ses_older"]).into_iter().filter(|s| s.0.starts_with("ses_old")).collect();
    assert_eq!(
        finished,
        [("ses_old".into(), "/o".into(), Some(false), None), ("ses_older".into(), "/kept".into(), Some(false), None)]
    );
    let got = listed(&[]);
    assert_eq!(
        got,
        [
            ("ses_a".into(), "/w".into(), Some(false), Some("It needs your permission to continue.".into())),
            ("ses_asks".into(), "/q".into(), Some(true), Some("It asked you a question.".into())),
            ("ses_busy".into(), "/b".into(), Some(true), None),
        ]
    );
    send(&dir, "ses_a", "k0", "stop there", true, &[], &Choice::default()).unwrap();
    send(&dir, "ses_a", "k3", "what is this", false, &[("image/png", "b25l".into())], &Choice::default()).unwrap();
    send(&dir, "ses_a", "k1", "do this next", false, &[], &Choice::default()).unwrap();
    assert!(
        send(&dir, "ses_gone", "k2", "hi", false, &[], &Choice::default())
            .unwrap_err()
            .to_string()
            .contains("does not know this session")
    );
    std::fs::remove_dir_all(&dir).unwrap();

    let requests = requests.lock().unwrap();
    let sent = requests.iter().rfind(|r| r.starts_with("POST /api/session/ses_a/prompt")).unwrap();
    let body: Value = serde_json::from_str(sent.splitn(4, ' ').nth(3).unwrap()).unwrap();
    assert_eq!(body, json!({ "id": "msg_k1", "text": "do this next", "delivery": "queue" }));
    let body = |key: &str| {
        serde_json::from_str::<Value>(requests.iter().find(|r| r.contains(key)).unwrap().splitn(4, ' ').nth(3).unwrap())
            .unwrap()
    };
    assert_eq!(body("msg_k3")["files"], json!([{ "name": "picture", "uri": "data:image/png;base64,b25l" }]));
    assert!(requests.iter().any(|r| r.contains("msg_k0") && r.contains(r#""delivery":"steer""#)));
    assert!(requests.iter().all(|r| !r.contains("quokka-77")), "the password is only in the header, never in a path");
}

#[test]
fn only_sessions_that_changed_or_had_a_command_are_asked_for_their_commands() {
    // By session: when it changed last, whether it works, and the names of its commands. None is an older server.
    type Rows = Vec<(&'static str, u64, bool, Option<Vec<&'static str>>)>;
    let (rows, asked) = (Arc::new(Mutex::new(Rows::new())), Arc::new(Mutex::new(Vec::new())));
    let (now_there, log) = (rows.clone(), asked.clone());
    let dir = serve("jobs", move |line, _| {
        let rows = now_there.lock().unwrap();
        Some(match () {
            _ if line.starts_with("GET /api/session?") => {
                let row = |(id, at, ..): &(&str, u64, bool, _)| json!({ "id": id, "time": { "updated": at } });
                (200, json!({ "data": rows.iter().map(row).collect::<Vec<_>>() }))
            }
            _ if line.contains("/active") => {
                let busy = rows.iter().filter(|row| row.2).map(|row| (row.0.to_string(), json!({})));
                (200, json!({ "data": busy.collect::<serde_json::Map<_, _>>() }))
            }
            _ if line.contains("/experimental/job?") => {
                let row = rows.iter().find(|row| line.contains(&format!("sessionID={}&", row.0))).unwrap();
                log.lock().unwrap().push(row.0);
                let job = |name: &&str| json!({ "id": name, "kind": "shell", "status": "running", "title": name });
                match &row.3 {
                    Some(names) => (200, json!({ "data": names.iter().map(job).collect::<Vec<_>>() })),
                    None => (404, json!({})),
                }
            }
            _ => (200, json!({ "data": [] })),
        })
    });
    let at = now();
    let round = |new: Rows| {
        *rows.lock().unwrap() = new;
        let said: Vec<_> = with_behind(&dir).unwrap().into_iter().flat_map(|(_, names)| names).collect();
        (said, std::mem::take(&mut *asked.lock().unwrap()))
    };
    let none = || Some(vec![]);
    let two = |changed, busy, names| vec![("job_a", changed, busy, names), ("job_b", at, false, none())];
    assert_eq!(round(two(at, false, none())), (vec![], vec!["job_a", "job_b"]));
    assert_eq!(round(two(at, false, none())), (vec![], vec![]), "nothing changed");
    assert_eq!(round(two(at, true, none())), (vec![], vec!["job_a"]), "it works");
    let serves = || Some(vec!["Serve"]);
    assert_eq!(round(two(at + 1, false, serves())), (vec!["Serve".into()], vec!["job_a"]));
    assert_eq!(round(two(at + 1, false, serves())), (vec!["Serve".into()], vec!["job_a"]), "it can end by itself");
    assert_eq!(round(two(at + 1, false, none())), (vec![], vec!["job_a"]));
    assert_eq!(round(two(at + 1, false, none())), (vec![], vec![]));
    let old = vec![("job_c", at, false, None), ("job_d", at, false, None)];
    assert_eq!(round(old), (vec![], vec!["job_c"]), "a server that does not say it is not asked for each");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_command_runs_through_a_request_of_its_own() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("command", move |line, body| {
        log.lock().unwrap().push(format!("{line} {body}"));
        match () {
            _ if line.starts_with("GET /api/session/ses_a ") => {
                Some((200, json!({ "data": { "location": { "directory": "/my shop/é" } } })))
            }
            _ if line.starts_with("GET /api/command?") => {
                Some((200, json!({ "data": [{ "name": "review", "description": "Look" }, { "name": "notes" }] })))
            }
            _ if body.contains("\"gone\"") => Some((404, json!({ "message": "Command not found: gone" }))),
            _ if body.contains("\"lost\"") => None,
            _ => Some((204, Value::Null)),
        }
    });
    let command = |name: &str, about: &str| crate::Command { name: name.into(), about: about.into() };
    assert_eq!(commands(&dir, "ses_a").unwrap(), [command("review", "Look"), command("notes", "")]);
    send(&dir, "ses_a", "k", "/review the cart", false, &[], &Choice::default()).unwrap();
    assert!(
        send(&dir, "ses_a", "k", "/gone", false, &[], &Choice::default())
            .unwrap_err()
            .to_string()
            .contains("(404): Command not found")
    );
    let lost = send(&dir, "ses_a", "k", "/lost", false, &[], &Choice::default()).unwrap_err().to_string();
    assert!(lost.contains("may have arrived") && !lost.contains("twice"), "{lost}");
    std::fs::remove_dir_all(&dir).unwrap();
    let requests = requests.lock().unwrap();
    assert!(
        requests[1].starts_with("GET /api/command?location%5Bdirectory%5D=%2Fmy%20shop%2F%C3%A9 "),
        "{}",
        requests[1]
    );
    let body: Value =
        serde_json::from_str(requests[2].strip_prefix("POST /api/session/ses_a/command HTTP/1.1 ").unwrap()).unwrap();
    assert_eq!(body, json!({ "name": "review", "text": "the cart", "delivery": "queue" }));
}

#[test]
fn a_session_changes_its_mode_before_it_gets_the_text() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("mode", move |line, body| {
        log.lock().unwrap().push(format!("{line} {body}"));
        let agent = |id: &str, mode: &str, hidden: bool| json!({ "id": id, "name": id.to_uppercase(), "description": "Does this. And that.", "mode": mode, "hidden": hidden });
        Some(match () {
            _ if line.starts_with("GET /api/session/ses_a ") => {
                (200, json!({ "data": { "location": { "directory": "/w" }, "agent": "build" } }))
            }
            _ if line.starts_with("GET /api/agent?location%5Bdirectory%5D=%2Fw ") => (
                200,
                json!({ "data": [agent("build", "primary", false), agent("mine", "all", false), agent("explore", "subagent", false), agent("title", "primary", true)] }),
            ),
            _ => (200, json!({})),
        })
    });
    let mode = |id: &str| Mode { id: id.into(), name: id.to_uppercase(), about: "Does this".into() };
    assert_eq!(
        modes(&dir, "ses_a").unwrap(),
        Modes { now: Some(mode("build")), all: vec![mode("build"), mode("mine")], ..Modes::default() }
    );
    requests.lock().unwrap().clear();
    let with = |id: &str| Choice { mode: Some(id.into()), ..Choice::default() };
    send(&dir, "ses_a", "k", "hi", false, &[], &with("mine")).unwrap();
    assert!(
        send(&dir, "ses_a", "k2", "never", false, &[], &with("explore"))
            .unwrap_err()
            .to_string()
            .contains("does not offer this mode")
    );
    std::fs::remove_dir_all(&dir).unwrap();
    let requests = requests.lock().unwrap();
    let posts: Vec<_> = requests.iter().filter_map(|line| line.strip_prefix("POST /api/session/ses_a/")).collect();
    assert_eq!(posts.len(), 2, "{posts:?}");
    assert!(posts[0] == r#"agent HTTP/1.1 {"agent":"mine"}"# && posts[1].starts_with("prompt "));
}

#[test]
fn a_session_changes_its_model_before_it_gets_the_text() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("model", move |line, body| {
        log.lock().unwrap().push(format!("{line} {body}"));
        Some(match () {
            _ if line.starts_with("GET /api/session/ses_a ") => (
                200,
                json!({ "data": { "location": { "directory": "/w" }, "model": { "providerID": "near", "id": "glm-6" } } }),
            ),
            _ if line.starts_with("GET /api/model?location%5Bdirectory%5D=%2Fw ") => (
                200,
                json!({ "data": [
                { "id": "gpt-6-sol", "providerID": "far", "variants": [{ "id": "low" }, { "id": "a b" }, { "id": "high" }], "experimental": { "defaultVariant": "low" } },
                { "id": "glm-6", "providerID": "far" }, { "id": "glm-6", "providerID": "near", "variants": [] },
                { "id": "gone", "providerID": "far", "enabled": false }, { "id": "--odd x", "providerID": "far" } ] }),
            ),
            _ if body.contains("unknown") => (404, json!({ "message": "Model not found" })),
            _ if line.contains("/model ") => (204, Value::Null),
            _ => (200, json!({})),
        })
    });
    let listed: Vec<_> =
        models(&dir, "ses_a").unwrap().into_iter().map(|m| (m.id, m.name, m.efforts, m.effort)).collect();
    let efforts = vec!["low".to_string(), "high".into()];
    assert_eq!(
        listed,
        [
            ("near/glm-6".into(), "GLM 6 (near)".into(), vec![], None),
            ("far/gpt-6-sol".into(), "GPT 6 Sol".into(), efforts, Some("low".into())),
            ("far/glm-6".into(), "GLM 6 (far)".into(), vec![], None),
        ]
    );
    requests.lock().unwrap().clear();
    send(&dir, "ses_a", "k", "hi", false, &[], &Choice::new(Some("far/gpt-6-sol"), Some("high"))).unwrap();
    let refused = send(&dir, "ses_a", "k2", "never", false, &[], &Choice::new(Some("far/unknown"), None))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("nothing was sent (404): Model not found"), "{refused}");
    std::fs::remove_dir_all(&dir).unwrap();
    let requests = requests.lock().unwrap();
    let model = requests[0].strip_prefix("POST /api/session/ses_a/model HTTP/1.1 ").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(model).unwrap(),
        json!({ "model": { "providerID": "far", "id": "gpt-6-sol", "variant": "high" } })
    );
    assert!(requests[1].starts_with("POST /api/session/ses_a/prompt ") && requests.len() == 3, "{requests:?}");
}

#[test]
fn a_running_turn_takes_another_model_and_a_free_session_waits_for_the_message() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("turn-model", move |line, body| {
        if line.starts_with("GET /api/session/active ") {
            return Some((200, json!({ "data": { "ses_busy": {} } })));
        }
        if line.starts_with("GET /api/session/ses_busy ") {
            return Some((
                200,
                json!({"data":{"location":{"directory":"/w"},"model":{"providerID":"far","id":"glm-6"}}}),
            ));
        }
        if line.starts_with("GET /api/model?") {
            return Some((200, json!({"data":[{"providerID":"far","id":"glm-6","variants":[{"id":"high"}]}]})));
        }
        log.lock().unwrap().push(format!("{line} {body}"));
        Some((204, Value::Null))
    });
    let choice = Choice::new(Some("far/glm-6"), None);
    assert!(turn_model(&dir, "ses_busy", &choice).unwrap());
    assert!(!turn_model(&dir, "ses_free", &choice).unwrap());
    assert!(turn_model(&dir, "ses_busy", &Choice::new(None, Some("high"))).unwrap());
    assert!(turn_model(&dir, "ses_busy", &Choice::new(None, Some("missing"))).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!turn_model(&dir, "ses_busy", &choice).unwrap(), "no server is started for it");
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with("POST /api/session/ses_busy/model "));
    let model = requests[1].strip_prefix("POST /api/session/ses_busy/model HTTP/1.1 ").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(model).unwrap(),
        json!({ "model": { "providerID": "far", "id": "glm-6", "variant": "high" } })
    );
}

#[test]
fn a_fork_is_a_copy_and_its_first_message_waits_in_the_queue() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("fork", move |line, body| {
        log.lock().unwrap().push(format!("{line} {body}"));
        Some(match () {
            _ if line.starts_with("POST /api/session/ses_a/fork ") => (200, json!({ "data": { "id": "ses_copy" } })),
            _ if line.starts_with("POST /api/session/ses_copy/prompt ") => (200, json!({})),
            _ if line.starts_with("POST /api/session/ses_odd/fork ") => (200, json!({ "data": { "id": "../x" } })),
            _ => (404, json!({})),
        })
    });
    let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
    for id in ["ses_a", "ses_odd", "ses_gone", "--x"] {
        store
            .conn
            .execute(
                "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?1, '/w', '', 0)",
                [id],
            )
            .unwrap();
    }
    let homes = crate::Homes { opencode: dir.clone(), ..Default::default() };
    let fork = |id: &str, text| crate::fork(&store, &homes, Agent::OpenCode, id, text).map_err(|e| e.to_string());
    assert_eq!(fork("ses_a", "try the other way").unwrap(), "ses_copy");
    assert_eq!(crate::queued(&store, "ses_copy").unwrap()[0].text, "try the other way");
    assert!(fork("ses_a", " ").is_err() && fork("ses_odd", "x").unwrap_err().contains("which session"));
    assert!(fork("ses_gone", "x").unwrap_err().contains("does not know"));
    assert!(fork("ses_unknown", "x").unwrap_err().contains("not on this computer") && fork("--x", "x").is_err());
    assert_eq!(super::fork(&dir, "ses_a", Some("msg_2")).unwrap(), "ses_copy");
    for key in ["k", "l"] {
        send(&dir, "ses_copy", key, "hi", false, &[], &Choice::default()).unwrap();
    }
    assert!(super::fork(&dir, "ses_gone", Some("msg_2")).unwrap_err().to_string().contains("this message"));
    std::fs::remove_dir_all(&dir).unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests[0], "POST /api/session/ses_a/fork HTTP/1.1 {}");
    assert_eq!(requests[3], r#"POST /api/session/ses_a/fork HTTP/1.1 {"before":"msg_2"}"#);
    assert!(
        requests[4].contains(r#""steer""#) && requests[5].contains(r#""queue""#),
        "the first message goes along with OpenCode's note"
    );
    assert_eq!(requests.len(), 7, "nothing is asked without text, for an unknown session or a strange id");
}

#[test]
fn a_stop_ends_only_the_turn_it_was_meant_for_and_the_queue_waits() {
    let (requests, runs) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new("i1")));
    let (log, ended) = (requests.clone(), runs.clone());
    let dir = serve("stop", move |line, _| {
        log.lock().unwrap().push(line.to_string());
        Some(match () {
            _ if line.starts_with("GET /api/session/ses_a/message?limit=1&order=desc&type=idle ") => {
                (200, json!({ "data": [{ "id": *ended.lock().unwrap() }] }))
            }
            _ if *ended.lock().unwrap() == "i8" && !line.contains("/message?") => return None,
            _ if line.starts_with("POST /api/session/ses_a/interrupt ") => (200, json!({ "interrupted": true })),
            _ if line.starts_with("GET /api/session/active ") => {
                let looked = log.lock().unwrap().iter().filter(|line| line.contains("/active ")).count();
                if looked == 3 {
                    *ended.lock().unwrap() = "i2";
                }
                (200, json!({ "data": { "ses_a": {} } }))
            }
            _ => (404, json!({})),
        })
    });
    let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
    store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('opencode.db#ses_a', 0, 'ses_a', '/w', '', 0)", []).unwrap();
    let homes = crate::Homes { opencode: dir.clone(), ..Default::default() };
    let stop = |session: &str, turn: &str| crate::stop(&store, &homes, session, turn).map_err(|e| e.to_string());
    let stopped = || agentmind::turns::stopped(&store.conn, "ses_a").unwrap();
    stop("ses_a", "i0").unwrap();
    assert!(!stopped() && requests.lock().unwrap().iter().all(|line| line.starts_with("GET ")));
    assert!(stop("ses_b", "i1").unwrap_err().contains("not on this computer") && stop("ses_a", "a\nb").is_err());
    stop("ses_a", "i1").unwrap();
    let looks = requests.lock().unwrap().iter().filter(|line| line.contains("/active ")).count();
    assert_eq!((stopped(), looks), (true, 3), "until the turn is over");
    *runs.lock().unwrap() = "i9";
    assert_eq!(stop("ses_a", "i9").unwrap_err(), "It is still working. Stop it there.");
    *runs.lock().unwrap() = "i8";
    assert!(stop("ses_a", "i8").unwrap_err().starts_with("Nobody says whether it stopped."), "no answer is no yes");
    // One that has quit runs nothing any more, and leaves its address behind.
    let gone = json!({ "url": "http://127.0.0.1:1", "password": "quokka-77" }).to_string();
    std::fs::write(dir.join("service.json"), gone).unwrap();
    assert!(!super::runs(&dir, "ses_a", "i8").unwrap());
    assert_eq!(stop("ses_a", "i8").unwrap_err(), OFF);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_finished_session_goes_on_after_the_server_was_started() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("start", move |line, _| {
        log.lock().unwrap().push(line.to_string());
        Some((200, json!({})))
    });
    let (file, away) = (dir.join("service.json"), dir.join("away.json"));
    std::fs::rename(&file, &away).unwrap();
    let finished = [("ses_old".to_string(), "/o".to_string())];
    let ready = || sessions(&dir, &finished).unwrap().iter().map(|s| s.busy).collect::<Vec<_>>();
    assert_eq!(ready(), [Some(false)], "no server runs");
    std::fs::write(&file, json!({ "url": "http://127.0.0.1:1", "password": "quokka-77" }).to_string()).unwrap();
    assert_eq!(ready(), [Some(false)], "it left its address behind");
    assert!(
        post(&dir, "/api/session/ses_old/prompt", json!({}), || Err("no such command".into())).is_err(),
        "nothing was sent"
    );
    post(&dir, "/api/session/ses_old/prompt", json!({}), || Ok(std::fs::rename(&away, &file)?)).unwrap().unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    post(&dir, "/api/session/ses_old/prompt", json!({}), || panic!("one runs already")).unwrap().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_task_starts_with_what_its_folder_offers_and_leaves_no_empty_session() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    // The server needs a moment until it knows a folder.
    let asked = Mutex::new(0);
    let dir = serve("begin", move |line, body| {
        if !line.starts_with("GET") {
            log.lock().unwrap().push(format!("{} {body}", line.trim_end_matches(" HTTP/1.1")));
        }
        Some(match () {
            _ if line.starts_with("GET /api/agent?location%5Bdirectory%5D=%2Fmy%20shop ") => {
                *asked.lock().unwrap() += 1;
                let rows = if *asked.lock().unwrap() < 2 {
                    json!([])
                } else {
                    json!([{ "id": "careful", "mode": "primary" }, { "id": "helper", "mode": "subagent" }])
                };
                (200, json!({ "data": rows }))
            }
            _ if line.starts_with("GET /api/model") => {
                (200, json!({ "data": [{ "providerID": "made", "id": "m", "variants": [{ "id": "high" }] }] }))
            }
            _ if line.starts_with("POST /api/session ") => (200, json!({ "data": { "id": "ses_new" } })),
            _ if body.contains("refused") => (400, json!({ "message": "no" })),
            _ => (200, json!({ "data": {} })),
        })
    });
    let begin = |text: &str, choice: &Choice| {
        begin::start_with(&dir, Path::new("/my shop"), text, &[], choice, || Err("it runs".into()))
            .map_err(|e| e.to_string())
    };
    let with = |mode: &str| Choice { mode: Some(mode.into()), ..Choice::new(Some("made/m"), Some("high")) };
    assert_eq!(begin("Continue the work of @\"Red cart\" \n\nhello", &with("careful")).unwrap(), "ses_new");
    assert!(begin("hello", &Choice::new(Some("made/gone"), None)).unwrap_err().contains("nothing was sent"));
    assert!(begin("hello", &with("helper")).unwrap_err().contains("nothing was sent"));
    assert!(begin("refused", &Choice::default()).unwrap_err().contains("refused"));
    std::fs::remove_dir_all(&dir).unwrap();
    let requests = requests.lock().unwrap();
    let made: Value = serde_json::from_str(requests[0].strip_prefix("POST /api/session ").unwrap()).unwrap();
    assert_eq!(
        made,
        json!({ "location": { "directory": "/my shop" }, "title": "Red cart", "agent": "careful", "model": { "id": "m", "providerID": "made", "variant": "high" } })
    );
    assert!(requests[1].starts_with("POST /api/session/ses_new/prompt ") && requests[1].contains("hello"));
    assert_eq!((requests.len(), requests[5].as_str()), (6, "DELETE /api/session/ses_new "), "{requests:?}");
}

#[test]
fn a_form_gets_its_answer_once_and_one_with_more_than_texts_stays_there() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let (posts, option) = (sent.clone(), |name: &str| json!({ "value": name, "label": name }));
    let form = json!({ "id": "frm_1", "sessionID": "ses_a", "title": "Questions", "fields": [
        { "key": "q0", "type": "string", "title": "Color", "description": "Which one?", "options": [option("Red"), option("Blue")], "custom": true },
        { "key": "q1", "type": "multiselect", "title": "Parts", "options": [option("Cart"), option("Coupons")] },
    ] });
    let mut other = form.clone();
    other["fields"][1]["type"] = "external".into();
    assert_eq!((live::form(&form).asks.len(), live::form(&other).asks.len()), (2, 0));
    let dir = serve("form", move |line, body| {
        let mut posts = posts.lock().unwrap();
        Some(if line.starts_with("GET ") {
            (200, json!({ "data": [form] }))
        } else {
            assert!(line.starts_with("POST /api/session/ses_a/form/frm_1/reply "), "{line}");
            posts.push(serde_json::from_str::<Value>(body).unwrap());
            if posts.len() == 1 { (200, json!({})) } else { (409, json!({ "message": "made up" })) }
        })
    });
    let said = |picks: &[usize], words: &str| Said { picks: picks.into(), words: words.into() };
    let answer = |all: Vec<Said>| permit(&dir, "ses_a", "frm_1", &Answer::Says(all)).map_err(|e| e.to_string());
    answer(vec![said(&[], "Green"), said(&[0, 1], "")]).unwrap();
    assert_eq!(answer(vec![said(&[1], ""), said(&[0], "")]).unwrap_err(), crate::ANSWERED);
    assert!(answer(vec![said(&[1], "")]).is_err() && answer(vec![said(&[1], ""), said(&[0], "own")]).is_err());
    assert!(permit(&dir, "ses_a", "frm_1", &Answer::AllowSession).is_err());
    let sent = sent.lock().unwrap();
    assert_eq!((sent.len(), &sent[0]), (2, &json!({ "answer": { "q0": "Green", "q1": ["Cart", "Coupons"] } })));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_window_is_as_large_as_that_of_the_last_model() {
    let lists = Arc::new(Mutex::new(0));
    let asked = lists.clone();
    let dir = serve("size", move |line, _| {
        let model =
            |provider: &str, size: i64| json!({ "id": "m", "providerID": provider, "limit": { "context": size } });
        let last = |provider: &str| (200, json!({ "data": [{ "model": { "id": "m", "providerID": provider } }] }));
        Some(match () {
            _ if line.starts_with("GET /api/session/ses_a/message?limit=1&order=desc&type=assistant ") => last("one"),
            _ if line.starts_with("GET /api/session/ses_b/message?") => last("two"),
            _ if line.starts_with("GET /api/model?location%5Bdirectory%5D=%2Fsize ") => {
                *asked.lock().unwrap() += 1;
                (200, json!({ "data": [model("one", 64_000), model("two", 32_000)] }))
            }
            _ => (200, json!({ "data": [] })), // One without an answer.
        })
    });
    let wanted = ["ses_a", "ses_b", "ses_new"].map(|id| (id.to_string(), "/size".to_string()));
    assert_eq!(sizes(&dir, &wanted), [("ses_a".into(), 64_000), ("ses_b".into(), 32_000)]);

    let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
    store.conn.execute("INSERT INTO context VALUES ('session:ses_a', 7, 500, NULL)", []).unwrap();
    let homes =
        crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.clone(), vscode: dir.join("no") };
    let open = LiveSession {
        agent: Agent::OpenCode,
        session: "ses_a".into(),
        cwd: "/size".into(),
        busy: Some(false),
        started_at: None,
        needs_you: None,
        can_send: true,
        blocked: None,
        joins: true,
    };
    crate::note_sizes(&store, &homes, Agent::OpenCode, &[open]).unwrap();
    let window = agentmind::usage::of(&store.conn, "session:ses_a").unwrap().unwrap().window.unwrap();
    assert_eq!(
        (window.used, window.size, *lists.lock().unwrap()),
        (500, Some(64_000), 1),
        "the long list is read once"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_session_answers_another_agent_and_hears_nothing_of_it() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dir = serve("answer", move |line, body| {
        log.lock().unwrap().push(format!("{line} {body}"));
        Some(match () {
            _ if line.starts_with("POST /api/session/ses_a/generate ") => {
                (200, json!({ "data": { "text": " The coupon. token=quokka77 ", "cost": 0 } }))
            }
            _ if line.starts_with("POST /api/session/ses_b/generate ") => {
                (200, json!({ "data": { "text": "", "cost": 0 } }))
            }
            _ if line.starts_with("POST /api/session/ses_gone/") => {
                (404, json!({ "_tag": "SessionNotFoundError", "message": "Session not found" }))
            }
            _ if line.starts_with("POST /api/session/ses_slow/") => {
                std::thread::sleep(Duration::from_millis(1500));
                (200, json!({}))
            }
            _ if line.starts_with("GET /api/session/active ") => (200, json!({ "data": {} })),
            _ => (404, json!({ "message": "no such path" })),
        })
    });
    let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
    for id in ["ses_a", "ses_b", "ses_gone", "ses_old", "ses_slow"] {
        store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/gone', '', 0)", [&format!("/d/opencode.db#{id}"), id]).unwrap();
    }
    let homes = crate::Homes { opencode: dir.clone(), ..crate::Homes::default() };
    let ask = |id: &str| crate::answer(&store, &homes, id, "What was wrong?", Duration::from_secs(1));
    assert_eq!(ask("ses_a").unwrap(), "The coupon. token=[secret removed: token]");
    for (id, why) in [
        ("ses_b", "gave no answer"),
        ("ses_gone", "says: Session not found"),
        ("ses_old", "Update it"),
        ("ses_slow", "within 1 seconds"),
    ] {
        assert!(ask(id).unwrap_err().contains(why), "{id}: {:?}", ask(id));
    }
    // A person can show it a picture.
    let copy = agentmind::pictures::keep(&dir, &b"\x89PNG\r\n\x1a\none"[..]).unwrap().unwrap();
    let homes = crate::Homes { data: dir.clone(), ..homes };
    let (shown, stop) = (agentmind::pictures::with("Is this it?", &[copy]), std::sync::atomic::AtomicBool::new(false));
    crate::answer_aside(&store, &homes, "ses_a", &shown, None, &Default::default(), &stop).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let requests = requests.lock().unwrap();
    assert!(requests.iter().any(|r| r.contains(r#""uri":"data:image/png;base64,"#)), "{requests:?}");
    assert!(
        requests.iter().all(|r| r.starts_with("GET /api/session/active ") || r.contains("/generate ")),
        "nothing is written: {requests:?}"
    );
    assert!(requests.iter().any(|r| r.contains("Another agent session asks") && r.contains("What was wrong?")));
}
