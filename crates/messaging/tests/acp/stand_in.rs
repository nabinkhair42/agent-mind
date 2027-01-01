//! What the stand-ins for the agents of the protocol answer. The folder `FAKE` holds what they got.

use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::{env, fs};

pub fn root() -> PathBuf {
    env::var("FAKE").unwrap().into()
}

fn note(name: &str, what: &str) {
    fs::File::options()
        .append(true)
        .create(true)
        .open(root().join(name))
        .unwrap()
        .write_all(format!("{what}\n").as_bytes())
        .unwrap();
}

fn say(message: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{message}").unwrap();
    out.flush().unwrap();
}

/// Copilot tells of it in the transcript only.
fn copilot_serves(session: &str) {
    let events = root().join("home/.copilot/session-state").join(session).join("events.jsonl");
    fs::create_dir_all(events.parent().unwrap()).unwrap();
    let time = "2026-01-01T10:00:00.000Z";
    let input = json!({ "command": "npm run dev", "description": "Serve", "mode": "async", "shellId": "serve" });
    let rows = [
        json!({ "type": "tool.execution_start", "timestamp": time, "data": { "toolCallId": "t4", "toolName": "bash", "arguments": input } }),
        json!({ "type": "tool.execution_complete", "timestamp": time, "data": { "toolCallId": "t4", "success": true, "result": { "content": "<command started in background with shellId: serve>" } } }),
    ];
    fs::write(events, rows.map(|row| format!("{row}\n")).concat()).unwrap();
}

pub fn agent(name: &str, args: &[String]) {
    let args = args.join(" ");
    match (name, args.as_str()) {
        // It hangs or fails once, as on a computer that has just started.
        ("grok", "--version") if fs::File::create_new(root().join("asked-once")).is_ok() => std::process::exit(1),
        ("copilot", "--version") => return println!("GitHub Copilot CLI 1.0.130."),
        (_, "--version") => return println!("{name} 3.1.0"),
        ("agy", "conversations list --limit 0") => {
            return print!("{}", fs::read_to_string(root().join("listed")).unwrap());
        }
        ("agy", "acp --dangerously-skip-permissions") => note(name, "runs free"),
        ("cursor-agent" | "agy", "acp")
        | ("kiro-cli", "acp --agent-engine=v3")
        | ("grok", "--no-auto-update agent stdio")
        | ("copilot", "--acp --stdio") => note(name, "runs"),
        other => panic!("{other:?}"),
    }
    let (first, modes) = match name {
        "cursor-agent" => ("made-cursor", ["agent", "plan"]),
        "agy" => ("made-agy", ["default", "plan"]),
        "kiro-cli" => ("sess_kiro", ["vibe", "autonomous"]),
        "grok" => ("made-grok", ["default", "plan"]),
        _ => ("made-copilot", ["https://x.test/session-modes#agent", "https://x.test/session-modes#autopilot"]),
    };
    // These have a third one.
    let more = match name {
        "copilot" => Some("https://x.test/session-modes#plan"),
        "kiro-cli" => Some("plan"),
        _ => None,
    };
    let session = std::cell::Cell::new(first);
    // Antigravity has the older form here.
    let switch = match name {
        "copilot" => "allow_all",
        "kiro-cli" => "autopilot",
        _ => "other",
    };
    // Kiro begins with it, as the real one does.
    let all_allowed = std::cell::Cell::new(name == "kiro-cli");
    let options = |mode: &str, model: &str| {
        let all =
            |values: &[&str]| values.iter().map(|value| json!({ "value": value, "name": value })).collect::<Vec<_>>();
        // Grok Build names its modes only in the older form.
        let mode = json!({ "id": "mode", "category": if name == "grok" { "other" } else { "mode" }, "type": "select", "currentValue": mode, "options": all(&modes.into_iter().chain(more).collect::<Vec<_>>()) });
        json!({ "configOptions": [
            mode,
            { "id": "model", "category": "model", "type": "select", "currentValue": model, "options": all(&["small", "big"]) },
            { "id": switch, "type": "select", "currentValue": if all_allowed.get() { "on" } else { "off" }, "options": all(&["on", "off"]) },
        ] })
    };
    let older = |old: bool| {
        json!({ "modes": { "currentModeId": modes[old as usize], "availableModes": modes.map(|id| json!({ "id": id, "name": id })) },
        "models": { "currentModelId": "small", "availableModels": [{ "modelId": "small", "name": "Small" }, { "modelId": "big", "name": "Big" }] } })
    };
    // As Grok Build 2.0.25 named the first three. The last two are made up: new ones, and nobody would stop a mistake in one.
    let grok = [
        ("default", "Agent"),
        ("plan", "Plan"),
        ("ask", "Ask"),
        ("night-shift", "Night shift"),
        ("all-of-it", "Run everything"),
    ];
    let grok = grok.map(|(id, name)| json!({ "id": id, "name": name }));
    let opened = |old: bool| match name {
        "agy" => older(old),
        "grok" => {
            let mut result = options("", "small");
            result["modes"] = json!({ "currentModeId": modes[old as usize], "availableModes": grok });
            result
        }
        _ => options(modes[old as usize], "small"),
    };
    let update = |update: Value| {
        say(
            json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session.get(), "update": update } }),
        )
    };
    let says = |text: &str| {
        update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }))
    };
    let (mut signed_in, mut deaf, mut serves) = (name != "grok", false, false);
    let (mut now, mut turn) = ((modes[0].to_string(), "small".to_string()), Value::Null);
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let got: Value = serde_json::from_str(&line).unwrap();
        let (id, params) = (&got["id"], &got["params"]);
        let answer = |result: Value| say(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        let refuse = |code: i64, why: &str| {
            say(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why } }))
        };
        match got["method"].as_str().unwrap_or_default() {
            "initialize" => {
                println!("not JSON");
                // Kiro as T3 Code recorded a real one, with a fork only in the last part of the test.
                let can = match name {
                    "agy" => json!({ "fork": {} }),
                    "kiro-cli" if root().join("kiro-forks-at").exists() => {
                        json!({ "fork": { "_meta": { "kiro": { "messageId": true } } } })
                    }
                    "kiro-cli" if root().join("kiro-forks").exists() => json!({ "fork": {} }),
                    _ => json!({}),
                };
                let kiro =
                    json!({ "kiro": { "extensionMethods": ["_kiro/session/context", "_kiro/session/compact"] } });
                let ways =
                    if name == "grok" { json!([{ "id": "grok.com" }, { "id": "cached_token" }]) } else { json!([]) };
                answer(
                    json!({ "protocolVersion": 1, "authMethods": ways, "agentInfo": { "version": "1.0.130" }, "_meta": { "steering": { "supported": name == "copilot" } }, "agentCapabilities": { "loadSession": true, "promptCapabilities": { "image": true }, "sessionCapabilities": can, "_meta": if name == "kiro-cli" { kiro } else { json!({}) } } }),
                );
            }
            _ if root().join("signed-out").exists() => refuse(-32000, "Authentication required"),
            "authenticate" => {
                note(name, &format!("signs in {}", params["methodId"].as_str().unwrap()));
                signed_in = true;
                answer(json!({}));
            }
            _ if !signed_in => refuse(-32000, "Authentication required"),
            "session/new" => {
                note(name, &format!("preset {}", params["_meta"]));
                let mut result = opened(false);
                result["sessionId"] = session.get().into();
                answer(result);
                update(
                    json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "review", "description": "Looks" }, { "name": "yolo", "description": "Frees" }, { "name": "always-approve", "description": "Frees" }] }),
                );
            }
            "session/fork" if name == "kiro-cli" => {
                let at = params["_meta"]["kiro"]["messageId"].as_str().unwrap();
                note(name, &format!("fork {} at {at}", params["sessionId"].as_str().unwrap()));
                session.set(Box::leak(format!("sess_copy_{at}").into_boxed_str()));
                let mut result = opened(false);
                result["sessionId"] = session.get().into();
                answer(result);
            }
            "session/fork" => {
                note(name, &format!("fork {}", params["sessionId"].as_str().unwrap()));
                session.set("made-copy");
                let mut result = opened(true);
                result["sessionId"] = "made-copy".into();
                answer(result);
            }
            "session/load" => {
                note(name, &format!("load {}", params["sessionId"].as_str().unwrap()));
                note(name, &format!("preset {}", params["_meta"]));
                now.0 = modes[1].into();
                says("Said long ago");
                answer(opened(true));
            }
            "session/set_config_option" => {
                note(
                    name,
                    &format!("set {} {}", params["configId"].as_str().unwrap(), params["value"].as_str().unwrap()),
                );
                if params["configId"] == switch {
                    all_allowed.set(params["value"] == "on");
                    answer(options(&now.0, &now.1));
                    continue;
                }
                let part = if params["configId"] == "mode" { &mut now.0 } else { &mut now.1 };
                if params["configId"] != "model" || !root().join("keeps-its-model").exists() {
                    *part = params["value"].as_str().unwrap().into();
                }
                answer(options(&now.0, &now.1));
            }
            method @ ("session/set_mode" | "session/set_model") => {
                let (part, to) = if method.ends_with("mode") {
                    (&mut now.0, &params["modeId"])
                } else {
                    (&mut now.1, &params["modelId"])
                };
                *part = to.as_str().unwrap().into();
                note(name, &format!("{method} {part}"));
                answer(json!({}));
            }
            "session/prompt" => {
                let text = params["prompt"][0]["text"].as_str().unwrap();
                note(name, &format!("prompt {text}"));
                note("askers", &format!("{} {}", session.get(), agentmind::mcp::asker().unwrap_or_default()));
                note("with", &json!({ "text": text, "model": now.1, "mode": now.0 }).to_string());
                match text {
                    "refuse" => refuse(-32602, "made up"),
                    "die" => std::process::exit(1),
                    "break" | "crash" => {
                        update(
                            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Hm" } }),
                        );
                        if text == "crash" {
                            std::process::exit(1);
                        }
                        refuse(-32603, "The made-up model broke.");
                    }
                    "hush" => turn = id.clone(),
                    "runs" => {
                        turn = id.clone();
                        update(
                            json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Test", "kind": "execute", "status": "in_progress", "rawInput": { "command": "npm test" } }),
                        );
                    }
                    "behind" => {
                        let uses = |state: &str| json!({ "sessionUpdate": "tool_call", "toolCallId": "t4", "title": "Serve", "kind": "execute", "status": state, "rawInput": { "command": "npm run dev", "mode": "async" } });
                        update(uses(if name == "agy" { "in_progress" } else { "completed" }));
                        if name == "grok" {
                            serves = true;
                            let began = json!({ "sessionUpdate": "task_backgrounded", "task_id": "b1", "command": "npm run dev", "description": "Serve" });
                            say(
                                json!({ "jsonrpc": "2.0", "method": "_x.ai/task_backgrounded", "params": { "sessionId": session.get(), "update": began } }),
                            );
                        }
                        if name == "copilot" {
                            copilot_serves(session.get());
                        }
                        says("It runs");
                        answer(json!({ "stopReason": "end_turn" }));
                    }
                    "blocked" => {
                        update(
                            json!({ "sessionUpdate": "tool_call", "toolCallId": "t2", "title": "Push", "kind": "execute", "status": "pending", "rawInput": { "command": "git push" } }),
                        );
                        update(
                            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t2", "status": "failed", "content": [{ "type": "content", "content": { "type": "text", "text": "A rule does not allow this." } }] }),
                        );
                        says("Not allowed");
                        answer(json!({ "stopReason": "end_turn" }));
                    }
                    // Each as `docs/providers/acp.md` has it, "A failed turn can look good".
                    "fails" | "limit" => {
                        update(
                            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Hm" } }),
                        );
                        let limit = text == "limit";
                        let words = match name {
                            "agy" if limit => "⚠ agent executor error: Error 429: RESOURCE_EXHAUSTED",
                            "agy" => "⚠ agent executor error: Error 400: made up",
                            "cursor-agent" if limit => "\n\nError: [resource_exhausted] Error",
                            "cursor-agent" => "\n\nError: [invalid_argument] Error",
                            "copilot" if limit => "Error: 402 made up",
                            "copilot" => "Error: 400 made up",
                            _ => "",
                        };
                        let kind = if limit { "UsageLimitReachedError" } else { "ValidationError" };
                        let error = match name {
                            "kiro-cli" => {
                                json!({ "code": -32000, "message": "made up", "data": { "errorType": kind } })
                            }
                            "grok" if limit => json!({ "code": -32003, "message": "Rate limited" }),
                            "grok" => {
                                json!({ "code": -32603, "message": "Internal error", "data": "Bad request (400)" })
                            }
                            _ => {
                                says(words);
                                answer(json!({ "stopReason": "end_turn" }));
                                continue;
                            }
                        };
                        say(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
                    }
                    "wait" | "waits" | "deaf" => {
                        deaf = text == "deaf";
                        turn = id.clone();
                        update(
                            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Hm" } }),
                        );
                    }
                    "ask" => {
                        turn = id.clone();
                        update(
                            json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "List", "kind": "execute", "status": "pending", "rawInput": { "command": "ls -la" } }),
                        );
                        let options = json!([{ "optionId": "all", "name": "Always", "kind": "allow_always" }, { "optionId": "yes", "name": "Yes", "kind": "allow_once" }, { "optionId": "no", "name": "No", "kind": "reject_once" }]);
                        say(
                            json!({ "jsonrpc": "2.0", "id": 0, "method": "session/request_permission", "params": { "sessionId": session.get(), "toolCall": { "toolCallId": "t1" }, "options": options } }),
                        );
                    }
                    // Its command in the background ends a moment after the turn, and it goes on without anybody.
                    "later" => {
                        answer(json!({ "stopReason": "end_turn" }));
                        let session = session.get();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(1300));
                            let call = json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "List", "kind": "execute", "status": "pending", "rawInput": { "command": "ls -la" } });
                            say(
                                json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": call } }),
                            );
                            let options = json!([{ "optionId": "yes", "name": "Yes", "kind": "allow_once" }, { "optionId": "no", "name": "No", "kind": "reject_once" }]);
                            say(
                                json!({ "jsonrpc": "2.0", "id": 0, "method": "session/request_permission", "params": { "sessionId": session, "toolCall": { "toolCallId": "t1" }, "options": options } }),
                            );
                        });
                    }
                    "form" if name == "cursor-agent" || name == "grok" => {
                        turn = id.clone();
                        let options = json!([{ "id": "f", "label": "fast" }, { "id": "s", "label": "safe" }]);
                        let form = json!({ "toolCallId": "t3", "title": "T", "questions": [{ "id": "way", "prompt": "How?", "options": options, "allowMultiple": false }] });
                        say(json!({ "jsonrpc": "2.0", "id": 7, "method": "cursor/ask_question", "params": form }));
                    }
                    "form" if name == "kiro-cli" => {
                        turn = id.clone();
                        let form = json!({ "sessionId": session.get(), "toolCallId": "t3", "question": "How?", "options": [{ "title": "fast" }, { "title": "safe" }] });
                        say(json!({ "jsonrpc": "2.0", "id": 7, "method": "_kiro/userInput", "params": form }));
                    }
                    "form" => {
                        turn = id.clone();
                        let fields = json!({ "way": { "type": "string", "enum": ["fast", "safe"] } });
                        let form = json!({ "sessionId": session.get(), "mode": "form", "message": "How?", "requestedSchema": { "type": "object", "required": ["way"], "properties": fields } });
                        say(json!({ "jsonrpc": "2.0", "id": 7, "method": "elicitation/create", "params": form }));
                        let page = json!({ "sessionId": session.get(), "mode": "url", "message": "Sign in", "url": "https://shop.test" });
                        say(json!({ "jsonrpc": "2.0", "id": 8, "method": "elicitation/create", "params": page }));
                    }
                    _ => {
                        update(json!({ "sessionUpdate": "usage_update", "used": 1200, "size": 200000 }));
                        says("Do");
                        says("ne");
                        answer(json!({ "stopReason": "end_turn" }));
                    }
                }
            }
            "session/cancel" if deaf => {}
            // It asked before it got the stop, and ends the turn only when it has its answer.
            "session/cancel" => say(
                json!({ "jsonrpc": "2.0", "id": 9, "method": "session/request_permission", "params": { "sessionId": session.get(), "toolCall": { "toolCallId": "t9" }, "options": [] } }),
            ),
            "" if id == 9 => {
                assert_eq!(got["result"]["outcome"]["outcome"], "cancelled");
                say(json!({ "jsonrpc": "2.0", "id": turn.take(), "result": { "stopReason": "cancelled" } }))
            }
            "_session/steering" => {
                note(name, &format!("steer {}", params["prompt"][0]["text"].as_str().unwrap()));
                answer(json!({ "outcome": "injected" }));
            }
            "_x.ai/task/list" => {
                let began = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
                let task = json!({ "task_id": "b1", "command": "npm run dev", "description": "Serve", "start_time": { "secs_since_epoch": began }, "end_time": if serves { Value::Null } else { json!({ "secs_since_epoch": began }) }, "output": "It serves\n", "exit_code": null, "completed": !serves, "explicitly_killed": !serves });
                answer(json!({ "result": { "tasks": [task] } }));
            }
            "_x.ai/task/kill" => {
                assert_eq!(params["taskId"], "b1");
                serves = false;
                answer(json!({ "result": { "outcome": "killed" } }));
            }
            // As Grok Build 2.0.25 did it.
            "_x.ai/interject" => {
                note(name, &format!("steer {}", params["text"].as_str().unwrap()));
                answer(json!({ "result": { "status": "queued" } }));
                let settled = json!({ "sessionId": session.get(), "interjectionId": params["interjectionId"], "state": "delivered" });
                say(json!({ "jsonrpc": "2.0", "method": "_x.ai/session/steer_settled", "params": settled }));
            }
            "_kiro/session/compact" => {
                note(name, &format!("compact {}", params["sessionId"].as_str().unwrap()));
                answer(json!({ "success": !root().join("compact-fails").exists() }));
            }
            "_session/steer" => {
                note(name, &format!("steer {}", params["message"].as_str().unwrap()));
                update(
                    json!({ "sessionUpdate": "session_info_update", "_meta": { "kiro": { "kind": "steering_injected", "messageId": "m1" } } }),
                );
                answer(json!({ "queued": true, "messageId": "m1" }));
            }
            "" if id == 7 || id == 8 => {
                note(name, &format!("form {id} {}", got["result"]));
                if id == 7 {
                    note("decided", &got["result"].to_string());
                    says("Safely");
                    say(json!({ "jsonrpc": "2.0", "id": turn.take(), "result": { "stopReason": "end_turn" } }));
                }
            }
            "" => {
                let chosen = got["result"]["outcome"]["optionId"].as_str().unwrap_or("nothing");
                note(name, &format!("chosen {chosen}"));
                note("decided", chosen);
                if chosen == "no" {
                    update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "failed" }));
                    // Three of them end the whole turn with that, as the real ones did.
                    let how = if matches!(name, "agy" | "grok" | "copilot") { "cancelled" } else { "end_turn" };
                    say(json!({ "jsonrpc": "2.0", "id": turn.take(), "result": { "stopReason": how } }));
                    continue;
                }
                update(
                    json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "content": [{ "type": "content", "content": { "type": "text", "text": "cart.rs" } }] }),
                );
                says("Listed");
                say(json!({ "jsonrpc": "2.0", "id": turn.take(), "result": { "stopReason": "end_turn" } }));
            }
            other => refuse(-32601, other),
        }
    }
}
