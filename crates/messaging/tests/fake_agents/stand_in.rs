//! What the stand-ins for `claude` and `codex` answer. The files in the folder `FAKE` say how, and hold what they got.

use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::{env, fs};

pub fn agent(name: &str, args: &[String]) {
    let root = env::var("FAKE").unwrap();
    let file = |name: &str| Path::new(&root).join(name);
    // Each account has its own list of plugins. That of the usual one is `FAKE` itself.
    let plugins = || Path::new(&env::var("CLAUDE_CONFIG_DIR").unwrap()).join("plugins");
    let got = args.iter().map(|a| format!("{a}|")).collect::<String>();
    let here = env::current_dir().unwrap().canonicalize().unwrap().display().to_string();
    if env::current_exe().unwrap().parent().unwrap().canonicalize().unwrap() != file("bin").canonicalize().unwrap() {
        fs::write(file("planted"), "").unwrap();
    }
    match (name, args[0].as_str()) {
        ("shell", _) => print!("welcome\n{}", file("bin").display()),
        ("claude", "auth") | ("codex", "login") => exit(file("signed-out").exists() as i32),
        ("claude", "plugin") if args[1..] == ["marketplace", "list", "--json"] => {
            print!("{}", fs::read_to_string(file("markets")).unwrap())
        }
        ("claude", "plugin") if args[1] == "list" => print!("{}", fs::read_to_string(plugins()).unwrap()),
        ("claude", "plugin") => {
            fs::File::options()
                .append(true)
                .create(true)
                .open(file("changed"))
                .unwrap()
                .write_all(format!("{got}\n").as_bytes())
                .unwrap();
            // As the real one, which cannot take out what is not there.
            let gone = args[1] == "uninstall" && fs::read_to_string(plugins()).is_ok_and(|list| list == "[]");
            if gone || plugins().with_file_name("broken").exists() {
                eprintln!("the stand-in refuses");
                exit(1);
            }
            let now = match args[1].as_str() {
                "uninstall" => "[]",
                "marketplace" => return,
                _ => r#"[{"id":"agentmind@agentmind","enabled":true}]"#,
            };
            fs::write(plugins(), now).unwrap();
        }
        ("claude", "--version") => {
            fs::File::options().append(true).create(true).open(file("asked")).unwrap().write_all(b"x").unwrap();
            println!("{} (Claude Code)", fs::read_to_string(file("version")).unwrap());
        }
        ("codex", "app-server") if args.get(1).is_some_and(|arg| arg == "proxy") => shared_server(&file),
        ("codex", "app-server") if here.ends_with("project") => {
            crate::codex::app_server(args, env::var("CODEX_HOME").map_or(file("codex"), PathBuf::from))
        }
        ("claude", "--safe-mode") | ("codex", "app-server") if file("no-models").exists() => exit(1),
        ("claude", "--safe-mode") | ("codex", "app-server") => {
            fs::write(file(&format!("{name}-models")), format!("{here}|{got}")).unwrap();
            // Like the real ones, it says other things first, and ends when nobody can ask any more.
            println!("{{\"type\":\"system\"}}\nnot JSON");
            for line in std::io::stdin().lock().lines().map_while(Result::ok).filter(|_| !file("silent").exists()) {
                let answer = match line {
                    _ if line.contains(r#""subtype":"initialize""#) => {
                        r#"{"type":"control_response","response":{"subtype":"success","response":{"models":[
                        {"value":"default","displayName":"Default"},
                        {"value":"opus","resolvedModel":"claude-opus-5-5","displayName":"Opus","supportedEffortLevels":["low","max"]},
                        {"value":"opusplan","resolvedModel":"claude-opus-5-5","displayName":"Opus Plan Mode"},
                        {"value":"--odd","displayName":"Odd"}]}}}"#
                    }
                    _ if line.contains("model/list") => {
                        r#"{"id":1,"result":{"data":[
                        {"model":"gpt-6-sol","displayName":"GPT-6-Sol","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"-c"}],"defaultReasoningEffort":"low"},
                        {"model":"secret","displayName":"Hidden","hidden":true}]}}"#
                    }
                    _ => continue,
                };
                println!("{}", answer.replace('\n', ""));
            }
        }
        ("codex", "--version") => println!("codex-cli 0.178.0"),
        ("claude", "agents") => println!(
            r#"[{{"id":"7c5dcf5d","sessionId":"7c5dcf5d-full","cwd":"/w","kind":"background","pid":1,"state":"working","status":"busy"}}]"#
        ),
        ("claude", "-p") => crate::line::claude(args),
        ("codex", "queue") => {
            fs::File::options()
                .append(true)
                .create(true)
                .open(file("codex-queue"))
                .unwrap()
                .write_all(got.as_bytes())
                .unwrap();
        }
        other => panic!("{other:?}"),
    }
}

/// Codex's shared server behind `codex app-server proxy`. It has the session that the file `shared` names, whose turn
/// runs while there is a file `turn`.
fn shared_server(file: &dyn Fn(&str) -> PathBuf) {
    let (mut stdin, mut stdout) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut line = String::new();
    while line != "\r\n" {
        line.clear();
        stdin.read_line(&mut line).unwrap();
    }
    stdout.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n").unwrap();
    let mut say = |message: Value| {
        let text = message.to_string();
        stdout.write_all(&[&[0x81, 126], &(text.len() as u16).to_be_bytes()[..], text.as_bytes()].concat()).unwrap();
        stdout.flush().unwrap();
    };
    let shared = fs::read_to_string(file("shared")).unwrap();
    let mut head = [0; 2];
    while stdin.read_exact(&mut head).is_ok() {
        let mut more = vec![0; if head[1] & 0x7f == 126 { 2 } else { 0 }];
        stdin.read_exact(&mut more).unwrap();
        let length = more.iter().fold(0, |all, byte| all << 8 | *byte as usize).max(if more.is_empty() {
            (head[1] & 0x7f) as usize
        } else {
            0
        });
        let mut frame = vec![0; 4 + length];
        stdin.read_exact(&mut frame).unwrap();
        let text: Vec<u8> = frame[4..].iter().enumerate().map(|(i, byte)| byte ^ frame[i % 4]).collect();
        let got: Value = serde_json::from_slice(&text).unwrap();
        if got["method"].is_null() {
            fs::write(file("decision"), got["result"]["decision"].as_str().unwrap()).unwrap();
            if file("unsure").exists() {
                continue;
            }
            say(
                json!({ "method": "serverRequest/resolved", "params": { "threadId": shared, "requestId": got["id"] } }),
            );
            continue;
        }
        let params = &got["params"];
        let turn = json!({ "id": "turn-1", "status": if file("turn").exists() { "inProgress" } else { "completed" }, "startedAt": 7, "items": [] });
        let turns = if file("new").exists() { json!([]) } else { json!([turn]) };
        let answer = match got["method"].as_str().unwrap() {
            "initialized" => continue,
            "initialize" => json!({}),
            "thread/read" if params["threadId"] == "odd" => json!({ "thread": {} }),
            "thread/read" => {
                json!({ "thread": { "status": { "type": if params["threadId"] == shared.as_str() { "idle" } else { "notLoaded" } } } })
            }
            "thread/loaded/list" => json!({ "data": [shared] }),
            "thread/turns/list" if file("no-turns").exists() => {
                say(json!({ "id": got["id"], "error": { "code": -32601, "message": "made up" } }));
                continue;
            }
            "thread/turns/list" => json!({ "data": turns }),
            "thread/resume" => json!({ "initialTurnsPage": { "data": turns } }),
            "thread/settings/update" if params["model"] == "refused" => {
                say(json!({ "id": got["id"], "error": { "code": -32600, "message": "made up" } }));
                continue;
            }
            "thread/settings/update" => {
                fs::write(file("settings"), params.to_string()).unwrap();
                json!({})
            }
            "turn/steer" => {
                assert_eq!(params["expectedTurnId"], "turn-1");
                fs::write(file("steered"), params["input"][0]["text"].as_str().unwrap()).unwrap();
                json!({ "turnId": "turn-1" })
            }
            "turn/interrupt" if params["turnId"] != "turn-1" || !file("turn").exists() => {
                say(json!({ "id": got["id"], "error": { "code": -32600, "message": "made up" } }));
                continue;
            }
            "turn/interrupt" => {
                assert_eq!(params["threadId"], shared.as_str());
                fs::remove_file(file("turn")).unwrap();
                json!({})
            }
            "thread/unsubscribe" => {
                fs::write(file("left"), "").unwrap();
                json!({ "status": "unsubscribed" })
            }
            other => panic!("{other}"),
        };
        // A question of the server's own can have the same number as the one it answers.
        say(
            json!({ "id": got["id"], "method": "item/fileChange/requestApproval", "params": { "threadId": "another" } }),
        );
        say(json!({ "id": got["id"], "result": answer }));
        if got["method"] == "thread/resume" {
            let asked = json!({ "threadId": shared, "itemId": "c1", "command": "make", "availableDecisions": ["accept", "acceptForSession", "cancel"] });
            say(json!({ "id": 0, "method": "item/commandExecution/requestApproval", "params": asked }));
        }
    }
}
