use super::*;

#[test]
fn codex_session_is_read() {
    let (dir, mut store) = setup("codex");
    let at = now(&store);
    let path = dir.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl");
    let mut rows = vec![json!({"type":"session_meta","timestamp":at,"payload":{"cwd":"/none/web"}})];
    rows.extend(
        [
            json!({"type":"message","role":"developer","content":[{"text":"system text"}]}),
            json!({"type":"message","role":"user","content":[{"text":"<environment_context>x</environment_context>"}]}),
            json!({"type":"message","role":"user","content":[{"text":"Fix the login bug"}]}),
            json!({"type":"custom_tool_call","call_id":"c","input":"*** Begin Patch\n*** Update File: src/login.rs\n+x"}),
            json!({"type":"custom_tool_call","call_id":"d","input":"git commit -m 'Fix login'"}),
            json!({"type":"custom_tool_call_output","call_id":"d","output":[{"type":"text","text":"[fix/login abcdef1] Fix login"}]}),
        ]
        .map(|payload| json!({"type":"response_item","timestamp":at,"payload":payload})),
    );
    write(&path, &rows);
    assert!(Ingester::new().file(&mut store, Agent::Codex, &path).unwrap());
    let recent = store.recent("", 1).unwrap();
    for want in [
        "Fix the login bug",
        "session:22222222-2222-2222-2222-222222222222",
        "local/web",
        "src/login.rs",
        "abcdef1 Fix login",
    ] {
        assert!(recent.contains(want), "missing {want} in {recent}");
    }
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_transcript_says_why_the_next_follow_up_has_to_wait() {
    use crate::turns::{Why::*, paused};
    let (dir, mut store) = setup("turns");
    let mut ingester = Ingester::new();
    let clock = std::cell::Cell::new(0);
    let mut read = |agent: Agent, id: &str, path: &Path, row: Value| {
        clock.set(clock.get() + 1);
        let mut row = row;
        row["timestamp"] = json!(format!("2026-12-24T01:{:02}:{:02}.000Z", clock.get() / 60, clock.get() % 60));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::options().append(true).create(true).open(path).unwrap().write_all(format!("{row}\n").as_bytes()).unwrap();
        ingester.file(&mut store, agent, path).unwrap();
        paused(&store.conn).unwrap().remove(id).map(|pause| (pause.why, pause.until))
    };

    let claude = dir.join(format!("{A}.jsonl"));
    let mut read_claude = |row| read(Agent::Claude, A, &claude, row);
    let said = |text: &str| assistant("", json!({"type":"text","text":text}));
    let failed = |error: &str, more: Value| {
        let mut row = said("made up");
        (row["isApiErrorMessage"], row["error"], row["quotaLimits"]) = (json!(true), json!(error), more);
        row
    };
    assert_eq!(read_claude(user("", "Fix the cart")), None);
    assert_eq!(read_claude(user("", "[Request interrupted by user]")), Some((Stopped, None)));
    assert_eq!(read_claude(user("", "Go on")), Some((Stopped, None)), "nothing was answered yet");
    assert_eq!(read_claude(said("Done")), None);
    let mut closes = user("", "[Request interrupted by user]");
    closes["interruptedByShutdown"] = json!(true);
    assert_eq!(read_claude(closes), None, "its program closed, and nobody stopped it");
    assert_eq!(
        read_claude(failed("rate_limit", json!({"status":"rejected","resetsAt":4102444800_i64}))),
        Some((Credit, Some(4102444800)))
    );
    assert_eq!(read_claude(failed("rate_limit", Value::Null)), Some((Error, None)), "only too busy for a moment");
    assert_eq!(read_claude(failed("billing_error", Value::Null)), Some((Credit, None)));
    let mut helper = said("words of a helper");
    helper["isSidechain"] = json!(true);
    assert_eq!(read_claude(helper), Some((Credit, None)));

    let id = "22222222-2222-2222-2222-222222222222";
    let codex = dir.join(format!("rollout-2026-12-24T01-02-03-{id}.jsonl"));
    let mut read_codex = |payload: Value| read(Agent::Codex, id, &codex, json!({"type":"event_msg","payload":payload}));
    let limits = |used: f64| json!({"type":"token_count","rate_limits":{"primary":{"used_percent":used,"resets_at":4102444800_i64},"secondary":{"used_percent":7.0,"resets_at":4102444900_i64}}});
    let ends = |error: &str| json!({"type":"task_complete","error":{"message":"made up","codex_error_info":error}});
    assert_eq!(read_codex(json!({"type":"task_started","started_at":1})), None);
    assert_eq!(read_codex(json!({"type":"turn_aborted","reason":"interrupted"})), Some((Stopped, None)));
    assert_eq!(read_codex(json!({"type":"task_complete"})), None);
    assert_eq!(read_codex(json!({"type":"turn_aborted","reason":"replaced"})), None);
    assert_eq!(read_codex(limits(100.)), None);
    assert_eq!(read_codex(ends("usage_limit_exceeded")), Some((Credit, Some(4102444800))));
    assert_eq!(read_codex(ends("server_overloaded")), Some((Error, None)));
    read_codex(limits(12.));
    assert_eq!(read_codex(ends("api_key_spend_limit_exceeded")), Some((Credit, None)));
    let context = json!({"type":"turn_context","timestamp":"2026-12-24T01:30:00.000Z","payload":{"sandbox_policy":{"type":"workspace-write"}}});
    File::options().append(true).open(&codex).unwrap().write_all(format!("{context}\n").as_bytes()).unwrap();

    let (id, copilot) = ("c1", dir.join("session-state/c1/events.jsonl"));
    let mut read_copilot =
        |kind: &str, data: Value| read(Agent::Copilot, id, &copilot, json!({"type":kind,"data":data}));
    assert_eq!(read_copilot("abort", json!({"reason":"user_initiated"})), Some((Stopped, None)));
    assert_eq!(read_copilot("assistant.message", json!({"content":"Done"})), None);
    assert_eq!(read_copilot("session.error", json!({"errorType":"quota"})), Some((Credit, None)));
    assert_eq!(read_copilot("session.error", json!({"errorType":"query"})), Some((Error, None)));
    assert_eq!(read_copilot("assistant.message", json!({"content":"Done"})), None);
    let no = json!({"type":"permission.completed","data":{"result":{"kind":"denied-interactively-by-user"}}});
    append(&copilot, format!("{no}\n").as_bytes());
    assert_eq!(read_copilot("abort", json!({"reason":"user_initiated"})), None, "a no is not a stop");
    append(&copilot, format!("{no}\n").as_bytes());
    assert_eq!(read_copilot("assistant.message", json!({"content":"Then not"})), None);
    assert_eq!(read_copilot("abort", json!({"reason":"user_initiated"})), Some((Stopped, None)), "it went on after it");
    assert_eq!(read_copilot("assistant.message", json!({"content":"Done"})), None);
    // The reader can come between any two rows.
    let answered = |kind: &str| json!({"result":{"kind":kind}});
    let no = "denied-interactively-by-user";
    assert_eq!(read_copilot("permission.completed", answered(no)), None);
    assert_eq!(read_copilot("permission.completed", answered("cancelled")), None, "another question of the same turn");
    let helper = json!({"type":"assistant.message","agentId":"h1","data":{"content":"I go on"}});
    append(&copilot, format!("{helper}\n").as_bytes());
    assert_eq!(read_copilot("abort", json!({"reason":"user_initiated"})), None, "nothing else went on after the no");
    assert_eq!(read_copilot("abort", json!({"reason":"user_initiated"})), Some((Stopped, None)), "a no counts once");
    assert_eq!(read_copilot("assistant.message", json!({"content":"Done"})), None);
    assert_eq!(read_copilot("permission.completed", answered(no)), None);
    assert_eq!(read_copilot("permission.completed", answered("approved")), None);
    assert_eq!(
        read_copilot("abort", json!({"reason":"user_initiated"})),
        Some((Stopped, None)),
        "the next was allowed"
    );

    // A graph from before the turns were kept looks for the last one once, and stores no message again.
    let kept = "SELECT session || why || rights || started || ended FROM turn WHERE started <> ''";
    ingester.file(&mut store, Agent::Codex, &codex).unwrap();
    let before = column(&store, kept);
    assert!(before[0].contains("creditwrite2026"), "{before:?}");
    store.conn.execute_batch("DELETE FROM turn WHERE started <> ''").unwrap();
    assert!(Ingester::new().file(&mut store, Agent::Codex, &codex).is_ok() && column(&store, kept) == before);
    let looked = store.conn.total_changes();
    assert!(!Ingester::new().file(&mut store, Agent::Codex, &codex).unwrap() && store.conn.total_changes() == looked);

    // A transcript that is written anew says all of it again.
    std::fs::write(&claude, format!("{}\n", user("2026-12-24T02:00:00.000Z", "Fix the cart"))).unwrap();
    ingester.file(&mut store, Agent::Claude, &claude).unwrap();
    assert!(!paused(&store.conn).unwrap().contains_key(A));
    assert_eq!(
        column(&store, "SELECT substr(started, 12, 8) || ' ' || substr(ended, 12, 8) FROM turn WHERE started <> ''"),
        ["01:00:09 01:00:17"]
    );

    // The last permission mode counts, also one that was chosen and not used yet.
    let mut goes_on_with = |row: Value| {
        File::options().append(true).open(&claude).unwrap().write_all(format!("{row}\n").as_bytes()).unwrap();
        ingester.file(&mut store, Agent::Claude, &claude).unwrap();
        crate::turns::rights(&store.conn).unwrap().get(A).copied()
    };
    let mut asked = user("2026-12-24T02:00:01.000Z", "Go on");
    asked["permissionMode"] = json!("acceptEdits");
    assert_eq!(goes_on_with(asked), Some(Rights::Write));
    assert_eq!(goes_on_with(json!({"type":"permission-mode","permissionMode":"plan"})), Some(Rights::Read));
    assert_eq!(goes_on_with(said("Done")), Some(Rights::Read));
    for judged in ["auto", "default", "dontAsk", "bypassPermissions"] {
        assert_eq!(goes_on_with(json!({"type":"permission-mode","permissionMode":judged})), None, "{judged}");
    }
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn copilot_sessions_keep_apart_what_a_person_typed() {
    let (dir, mut store) = setup("copilot");
    let at = now(&store);
    let path = dir.join("session-state").join(A).join("events.jsonl");
    let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":at,"data":data});
    let mut helper = row("assistant.message", json!({"content":"words of a helper"}));
    helper["agentId"] = json!("h1");
    write(
        &path,
        &[
            row("session.start", json!({"sessionId":A,"context":{"cwd":"/none/shop"}})),
            row("user.message", json!({"content":"Add coupon support","transformedContent":"hidden"})),
            row("user.message", json!({"content":"from another agent","source":"agent-7"})),
            row("user.message", json!({"content":"go on","isAutopilotContinuation":true})),
            helper,
            row("assistant.message", json!({"content":"Coupons work now"})),
            row(
                "tool.execution_start",
                json!({"toolCallId":"c1","toolName":"bash","arguments":{"command":"git commit -m x"}}),
            ),
        ],
    );
    assert_eq!(transcripts(&[(Agent::Copilot, &dir)]), [(Agent::Copilot, path.clone())]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Copilot, &path).unwrap();
    let printed = "[main (root-commit) 1a2b3c4] Add coupons\n<exited with exit code 0>";
    let done = [
        row(
            "tool.execution_complete",
            json!({"toolCallId":"c0","success":true,"fileEdits":[{"path":"/none/shop/src/cart.rs","kind":"edit"}]}),
        ),
        row("tool.execution_complete", json!({"toolCallId":"c1","success":true,"result":{"content":printed}})),
    ];
    append(&path, done.map(|r| format!("{r}\n")).concat().as_bytes());
    ingester.file(&mut store, Agent::Copilot, &path).unwrap();
    assert_eq!(messages(&store), ["Add coupon support", "Coupons work now"]);
    let session = column(&store, "SELECT DISTINCT src FROM edge WHERE rel IN ('committed', 'edited')");
    assert_eq!(session, [format!("session:{A}")]);
    assert_eq!(
        column(&store, "SELECT label FROM node WHERE kind IN ('commit', 'file') ORDER BY kind"),
        ["1a2b3c4 Add coupons", "src/cart.rs"]
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_knows_the_model_it_last_used() {
    let (dir, mut store) = setup("models");
    let at = "2026-01-02T03:04:05.000Z";
    let used =
        |store: &Store| column(store, "SELECT replace(body, char(10), ' ') FROM node WHERE kind = 'session'").remove(0);
    let mut ingester = Ingester::new();
    let answer = |model: &str, effort: Option<&str>| {
        let mut row = assistant(at, json!({"type":"text","text":"Done."}));
        (row["message"]["model"], row["effort"]) = (json!(model), json!(effort));
        row
    };
    let claude = dir.join(format!("projects/shop/{A}.jsonl"));
    write(&claude, &[user(at, "Fix it"), answer("claude-opus-5-5", Some("high"))]);
    assert!(ingester.file(&mut store, Agent::Claude, &claude).unwrap());
    assert_eq!(used(&store), "claude-opus-5-5 high");
    // Claude Code's own words name no model, and a helper's model is not that of the session.
    let mut helper = answer("claude-haiku-5-5", None);
    helper["isSidechain"] = json!(true);
    append(&claude, format!("{}\n{helper}\n", answer("<synthetic>", None)).as_bytes());
    ingester.file(&mut store, Agent::Claude, &claude).unwrap();
    assert_eq!(used(&store), "claude-opus-5-5 high");
    append(&claude, format!("{}\n", answer("claude-sonnet-5-5", None)).as_bytes());
    ingester.file(&mut store, Agent::Claude, &claude).unwrap();
    assert_eq!(used(&store), "claude-sonnet-5-5");

    // A graph from before it knew models looks for them once, and stores nothing else again.
    store.conn.execute_batch("UPDATE node SET body = ''; ALTER TABLE source DROP COLUMN used;").unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    // Only now: a graph that opens with an empty list of changes shares everything for the first time.
    store.conn.execute_batch("DELETE FROM change").unwrap();
    assert!(Ingester::new().file(&mut store, Agent::Claude, &claude).unwrap());
    assert_eq!(used(&store), "claude-sonnet-5-5");
    assert_eq!(column(&store, "SELECT id FROM change"), [format!("session:{A}")], "only this goes to teammates");
    assert!(!Ingester::new().file(&mut store, Agent::Claude, &claude).unwrap());
    drop(store);

    let (_, mut store) = setup("models");
    let codex = dir.join(format!("sessions/2026/01/02/rollout-2026-01-02T03-04-05-{A}.jsonl"));
    let turn = |model: &str, effort: Option<&str>| json!({"type":"turn_context","timestamp":at,"payload":{"cwd":"/none/shop","model":model,"effort":effort}});
    let said = json!({"type":"response_item","timestamp":at,"payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix it"}]}});
    write(&codex, &[turn("gpt-6-sol", Some("low")), said]);
    ingester.file(&mut store, Agent::Codex, &codex).unwrap();
    assert_eq!(used(&store), "gpt-6-sol low");
    append(&codex, format!("{}\n", turn("gpt-6.3-astra", None)).as_bytes());
    ingester.file(&mut store, Agent::Codex, &codex).unwrap();
    assert_eq!(used(&store), "gpt-6.3-astra", "also before anything is said in the new turn");
    drop(store);

    let (_, mut store) = setup("models");
    let copilot = dir.join(format!("session-state/{A}/events.jsonl"));
    let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":at,"data":data});
    write(
        &copilot,
        &[
            row(
                "session.start",
                json!({"context":{"cwd":"/none/shop"},"selectedModel":"auto","reasoningEffort":"medium"}),
            ),
            row("user.message", json!({"content":"Fix it"})),
            row("assistant.message", json!({"content":"Done.","model":"gpt-6-sol"})),
        ],
    );
    ingester.file(&mut store, Agent::Copilot, &copilot).unwrap();
    assert_eq!(used(&store), "gpt-6-sol medium");
    append(&copilot, format!("{}\n", row("session.model_change", json!({"newModel":"claude-opus-5-5"}))).as_bytes());
    ingester.file(&mut store, Agent::Copilot, &copilot).unwrap();
    assert_eq!(used(&store), "claude-opus-5-5");
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn antigravity_steps_can_repeat_and_the_uncut_log_is_preferred() {
    let (dir, mut store) = setup("antigravity");
    let logs = dir.join("antigravity-cli").join("brain").join(A).join(".system_generated").join("logs");
    let (short, full) = (logs.join("transcript.jsonl"), logs.join("transcript_full.jsonl"));
    let step = |n: u8, source: &str, kind: &str, content: &str| json!({"step_index":n,"source":source,"type":kind,"created_at":now(&store),"content":content});
    let mut works = step(1, "MODEL", "PLANNER_RESPONSE", "Working on it");
    works["tool_calls"] = json!([
        {"name":"run_command","args":{"CommandLine":"git commit -m x","Cwd":"/none/shop"},"output":"[main 1a2b3c4] Add coupons"},
        {"name":"write_file","args":{"Path":"/none/shop/src/cart.rs"}},
        {"name":"replace_file_content","args":{"TargetFile":"/none/shop/src/Invoices, March.md"}},
    ]);
    let rows = [
        step(0, "USER_EXPLICIT", "USER_INPUT", "Add coupon support"),
        works,
        step(2, "MODEL", "VIEW_FILE", "text of a file"),
        step(3, "SYSTEM", "NOTE", "text of the program"),
        step(1, "MODEL", "PLANNER_RESPONSE", "Coupons work now"),
    ];
    write(&short, &rows[..1]);
    assert_eq!(transcripts(&[(Agent::Antigravity, &dir)]), [(Agent::Antigravity, short)]);
    write(&full, &rows[..1]);
    assert_eq!(transcripts(&[(Agent::Antigravity, &dir)]), [(Agent::Antigravity, full.clone())]);
    let mut ingester = Ingester::new();
    let projects =
        |store: &Store| column(store, "SELECT p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in'");
    ingester.file(&mut store, Agent::Antigravity, &full).unwrap();
    assert_eq!(projects(&store), ["local/unknown"]);
    append(&full, rows[1..].iter().map(|r| format!("{r}\n")).collect::<String>().as_bytes());
    ingester.file(&mut store, Agent::Antigravity, &full).unwrap();
    assert_eq!(projects(&store), ["local/shop"]);
    assert_eq!(messages(&store), ["Add coupon support", "Coupons work now"]);
    assert_eq!(
        column(&store, "SELECT label FROM node WHERE kind IN ('commit', 'file') ORDER BY kind, label"),
        ["1a2b3c4 Add coupons", "src/Invoices, March.md", "src/cart.rs"]
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_patch_names_its_files_however_it_is_escaped() {
    let raw = "*** Begin Patch\n*** Update File: src\\new.rs\n+x\n*** Add File: b c.rs\n+y\n*** End Patch";
    let once = json!({"input": raw}).to_string();
    let twice = json!({"code": once}).to_string();
    for input in
        [raw, &raw.replace('\n', "\r\n"), &once, &twice, "a('*** Begin Patch' + '\\n*** Update File: src/new.rs\\n+x')"]
    {
        let row = json!({"type":"response_item","payload":{"type":"function_call","call_id":"c","arguments":input}});
        let mut pass = Pass { session: "s".into(), ..Pass::new(Source::default(), None) };
        let files = codex_events(&row, &mut pass)
            .into_iter()
            .filter_map(|e| if let Event::Edited(file) = e { Some(file.replace('\\', "/")) } else { None });
        assert_eq!(
            files.collect::<Vec<_>>(),
            ["src/new.rs", "b c.rs"][..if input.starts_with('a') { 1 } else { 2 }],
            "{input}"
        );
    }
    let named = |tool: &str, input: Value| edited(tool, &input).len();
    assert_eq!((named("ApplyPatch", json!({"input": raw})), named("Write", json!({"file_path": "a, b.md"}))), (2, 1));
}

#[test]
fn a_transcript_goes_on_after_codex_compresses_and_unpacks_it() {
    let (dir, mut store) = setup("compressed");
    let day = ["sessions", "2026", "12", "24"].iter().fold(dir.clone(), |folder, part| folder.join(part));
    let plain = day.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl");
    let zst = plain.with_extension("jsonl.zst");
    let at = now(&store);
    let row = |payload: Value| format!("{}\n", json!({"type":"response_item","timestamp":at,"payload":payload}));
    let say = |text: &str| row(json!({"type":"message","role":"user","content":[{"text":text}]}));
    let pack = |text: &str| compress_to_vec(text.as_bytes(), CompressionLevel::Fastest);
    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Codex, &dir)]);
        assert_eq!(found.len(), 1);
        ingester.file(store, found[0].0, &found[0].1)
    };
    let commit = row(json!({"type":"custom_tool_call","call_id":"d","input":"git commit -m 'Fix login'"}));
    let mut text = say("one") + &say(&"long ".repeat(500_000)) + &commit;
    write(&plain, &[]);
    std::fs::write(&plain, &text).unwrap();
    assert!(scan(&mut store).unwrap());
    let before = messages(&store);

    std::fs::write(&zst, pack("not this one")).unwrap();
    assert!(!scan(&mut store).unwrap(), "the plain file comes first");
    std::fs::write(&zst, pack(&text)).unwrap();
    std::fs::remove_file(&plain).unwrap();
    assert!(!scan(&mut store).unwrap(), "nothing new");
    assert_eq!(messages(&store), before);

    // More was said before the file was compressed than was read.
    text += &row(json!({"type":"custom_tool_call_output","call_id":"d","output":"[main abcdef1] Fix login"}));
    text += &say("two");
    std::fs::write(&zst, pack(&text)).unwrap();
    assert!(scan(&mut store).unwrap());
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'"), ["abcdef1 Fix login"]);

    std::fs::write(&plain, text + &say("three")).unwrap();
    std::fs::remove_file(&zst).unwrap();
    assert!(scan(&mut store).unwrap());
    let mut said = messages(&store);
    said.retain(|m| !before.contains(m));
    assert_eq!(said, ["two", "three"]);
    assert_eq!(messages(&store).len(), 4);
    assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'session'").len(), 1);
    assert_eq!(column(&store, "SELECT path FROM source"), [plain.to_string_lossy()]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_damaged_compressed_transcript_is_an_error_until_it_changes() {
    let (dir, mut store) = setup("damaged");
    let zst = dir.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl.zst");
    let row = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"hello"}]}});
    let good = compress_to_vec(format!("{row}\n").as_bytes(), CompressionLevel::Fastest);
    let mut ingester = Ingester::new();
    for bad in [&good[..good.len() - 9], b"no zstd", &[&good[..], b"more"].concat()] {
        std::fs::write(&zst, bad).unwrap();
        assert!(ingester.file(&mut store, Agent::Codex, &zst).is_err());
        assert!(messages(&store).is_empty());
    }
    std::fs::write(&zst, &good).unwrap();
    assert!(ingester.file(&mut store, Agent::Codex, &zst).unwrap());
    assert_eq!(messages(&store), ["hello"]);

    let read = |left| {
        let frame = StreamingDecoder::new(&good[..]).unwrap();
        Unpacked { frame, left }.read_to_end(&mut Vec::new())
    };
    let size = read(UNPACKED).unwrap() as u64;
    assert!(read(size).is_ok() && read(size - 1).is_err());
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn threads_codex_imported_are_not_read_twice() {
    let (dir, mut store) = setup("imports");
    let thread = |n: u8| format!("{n}2222222-2222-2222-2222-222222222222");
    std::fs::write(dir.join("original.jsonl"), "").unwrap();
    let record = |n, file: &str| json!({"imported_thread_id": thread(n), "source_path": dir.join(file)});
    let list = json!({"records": [record(1, "original.jsonl"), record(2, "deleted.jsonl")]});
    std::fs::write(dir.join("external_agent_session_imports.json"), list.to_string()).unwrap();
    let imported_at = "2026-12-24T00:00:00.000Z";
    let message = |id: Value, text: &str| json!({"type":"response_item","timestamp":imported_at,"payload":{"type":"message","role":"user","id":id,"content":[{"text":text}]}});
    for n in [1, 2] {
        let path = dir.join(format!("sessions/2026/12/24/rollout-2026-12-24T00-00-00-{}.jsonl", thread(n)));
        write(
            &path,
            &[
                json!({"type":"event_msg","timestamp":imported_at,"payload":{"type":"task_started","started_at":1767225600}}),
                message(Value::Null, &format!("copied {n}")),
                message(Value::Null, "[external_agent_tool_call: Bash]"),
                message(json!("m1"), &format!("continued {n}")),
            ],
        );
        Ingester::new().file(&mut store, Agent::Codex, &path).unwrap();
    }
    assert_eq!(messages(&store), ["continued 1", "copied 2", "continued 2"]);
    assert_eq!(column(&store, "SELECT at FROM node WHERE body = 'copied 2'"), ["2026-01-01T00:00:00.000Z"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_imported_thread_with_an_odd_time_is_read() {
    let (dir, mut store) = setup("odd-import");
    let list = json!({"records": [{"imported_thread_id": A, "source_path": dir.join("deleted.jsonl")}]});
    std::fs::write(dir.join("external_agent_session_imports.json"), list.to_string()).unwrap();
    let path = dir.join(format!("sessions/2026/12/24/rollout-2026-12-24T00-00-00-{A}.jsonl"));
    let row =
        |kind: &str, payload: Value| json!({"type":kind,"timestamp":"2026-12-24T00:00:00.000Z","payload":payload});
    let rows = [
        row("event_msg", json!({"type":"task_started","started_at":i64::MAX})),
        row("response_item", json!({"type":"message","role":"user","content":[{"text":"copied"}]})),
    ];
    write(&path, &rows);
    assert!(Ingester::new().file(&mut store, Agent::Codex, &path).unwrap());
    assert_eq!(messages(&store), ["copied"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
