use super::*;

#[test]
fn subagents_add_edits_to_the_session_that_started_them() {
    let (dir, mut store) = setup("subagents");
    let at = now(&store);
    let main = dir.join(format!("projects/p/{A}.jsonl"));
    let sub = dir.join(format!("projects/p/{A}/subagents/workflows/w/agent-1.jsonl"));
    write(&main, &[user(&at, "Build it")]);
    write(
        &sub,
        &[
            user(&at, "Write the cart"),
            assistant(&at, json!({"type":"text","text":"Done"})),
            edit(&at, "/none/shop/cart.rs"),
        ],
    );
    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Claude, &dir)]);
        assert_eq!(found.iter().map(|f| &f.1).collect::<Vec<_>>(), [&main, &sub]);
        for (agent, path) in found {
            ingester.file(store, agent, &path).unwrap();
        }
    };
    let edited = "SELECT s.label || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst JOIN node s ON s.id = e.src WHERE rel = 'edited' AND s.kind = 'session'";
    scan(&mut store);
    assert_eq!(messages(&store), ["Build it"]);
    assert_eq!(column(&store, edited), ["Build it cart.rs"]);
    write(&main, &[user(&at, "Build it well")]);
    scan(&mut store);
    assert_eq!(column(&store, edited), ["Build it well cart.rs"], "a rewritten session keeps its subagents' edits");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

fn agents(store: &Store) -> Vec<String> {
    column(
        store,
        "SELECT n.label || '|' || replace(n.body, char(10), '|') || '|' || substr(e.at, 12, 5) || '|' || coalesce((SELECT p.label FROM edge s
           JOIN node p ON p.id = s.dst WHERE s.src = n.id AND s.rel = 'started_by'), '')
         FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'part_of' WHERE n.kind = 'subagent' ORDER BY n.label",
    )
}

fn said_by_agents(store: &Store) -> Vec<String> {
    column(
        store,
        "SELECT n.label || ': ' || n.body FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.kind = 'submessage' ORDER BY n.rowid",
    )
}

#[test]
fn subagents_are_kept_with_their_task_state_and_words() {
    let (dir, mut store) = setup("agents");
    let folder = dir.join(format!("projects/p/{A}/subagents"));
    let at = |minute: u8| format!("2026-01-01T10:{minute:02}:00.000Z");
    let (lead, helper) = (folder.join("agent-a11.jsonl"), folder.join("agent-acompact-0123456789abcdef.jsonl"));
    let about =
        |path: &Path, about: Value| std::fs::write(path.with_extension("meta.json"), about.to_string()).unwrap();
    write(&dir.join(format!("projects/p/{A}.jsonl")), &[user(&at(0), "Build it")]);
    let mut prompt = user(&at(1), "<task>Look at the cart</task>");
    prompt["origin"] = json!({"kind": "coordinator"});
    write(&lead, &[prompt, edit(&at(2), "/none/shop/cart.rs")]);
    about(&lead, json!({"description": "Find\nthe cart, token=quokka77", "agentType": "Explore", "spawnDepth": 1}));
    // Started by the other one, in a workflow that wants an answer in a fixed form.
    let below = folder.join("workflows/w/agent-aname-b22.jsonl");
    let form = json!({"type":"tool_use","id":"s","name":"StructuredOutput","input":{}});
    write(
        &below,
        &[
            user(&at(3), "Check it"),
            assistant(&at(4), form),
            result(&at(5), "s", "Structured output provided successfully"),
        ],
    );
    about(&below, json!({"description": "Check", "parentAgentId": "a11", "stoppedByUser": "maybe"}));
    write(&below.with_file_name("journal.jsonl"), &[user(&at(6), "not an agent")]);
    // Nobody started this one, and the last one is from before Claude Code wrote anything beside it.
    write(&helper, &[user(&at(6), "Shorten the session"), edit(&at(6), "/none/shop/notes.md")]);
    write(
        &folder.join("agent-0a1b2c3d.jsonl"),
        &[user(&at(7), "Old\nprompt"), assistant(&at(8), json!({"type":"text","text":"Maybe done"}))],
    );

    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Claude, &dir)]);
        found.into_iter().filter(|(agent, path)| ingester.file(store, *agent, path).unwrap()).count()
    };
    assert_eq!(scan(&mut store), 6);
    assert_eq!(scan(&mut store), 0, "nothing new");
    let task = "Find the cart, token=[secret removed: token]";
    assert_eq!(
        agents(&store),
        [&format!("Check|ended||10:03|{task}"), &format!("{task}|1|Explore|10:01|"), "Old|0||10:07|"]
    );
    assert_eq!(
        said_by_agents(&store),
        ["user: Old\nprompt", "assistant: Maybe done", "user: <task>Look at the cart</task>", "user: Check it"]
    );
    let edits = |store: &Store| {
        column(store, "SELECT src || ' ' || dst FROM edge WHERE rel = 'edited' ORDER BY 1")
            .into_iter()
            .map(|e| e.replace(A, "S").split(':').take(2).collect::<Vec<_>>().join(":"))
            .collect::<Vec<_>>()
    };
    assert_eq!(edits(&store).iter().filter(|e| e.starts_with("session:S ")).count(), 2, "both count for the session");
    assert_eq!(edits(&store).iter().filter(|e| e.starts_with("subagent:S/agent-a11 ")).count(), 1);

    assert_eq!((messages(&store).len(), column(&store, "SELECT id FROM node WHERE kind = 'session'").len()), (1, 1));
    assert!(["cart", "Explore"].iter().all(|word| !store.search(word, "").unwrap().contains("Look at")));
    let recent = store.recent("", 1_000_000).unwrap();
    assert!(recent.matches("## ").count() == 1 && !recent.contains("Maybe done"), "{recent}");

    // It goes on, and ends without another row. Only the file beside it says so.
    append(&lead, format!("{}\n", result(&at(9), "e", "ok")).as_bytes());
    assert_eq!(scan(&mut store), 1);
    assert_eq!(agents(&store)[1], format!("{task}|0|Explore|10:01|"));
    about(&lead, json!({"description": "Find the cart", "agentType": "Explore", "finished": true}));
    assert_eq!(scan(&mut store), 1);
    assert_eq!(agents(&store)[1], "Find the cart|ended|Explore|10:01|");
    about(&lead, json!({"description": "Find the cart", "agentType": "Explore", "revivedAt": 1}));
    append(&lead, format!("{}\n", user(&at(20), "And the tests")).as_bytes());
    assert_eq!(scan(&mut store), 1);
    assert_eq!(agents(&store)[1], "Find the cart|0|Explore|10:01|");

    // A transcript written anew replaces what this agent said and edited, but not what the session edited.
    write(&lead, &[user(&at(1), "Look again")]);
    scan(&mut store);
    assert!(
        said_by_agents(&store).contains(&"user: Look again".into())
            && !said_by_agents(&store).iter().any(|s| s.contains("tests"))
    );
    assert_eq!(edits(&store).len(), 2, "{:?}", edits(&store));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_subagent_ended_or_waits_for_its_tools() {
    let tool = |id: &str| json!({"type":"tool_use","id":id,"name":"Bash","input":{}});
    let done = |id: &str| result("", id, "ok");
    let mut last = assistant("", json!({"type":"text","text":"All done"}));
    last["message"]["stop_reason"] = json!("end_turn");
    let stopped = json!({"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}});
    let mut running = Some(0);
    let mut states = Vec::new();
    for row in [
        user("", "Go"),
        assistant("", tool("a")),
        assistant("", tool("b")),
        done("a"),
        json!({"type":"progress"}),
        done("b"),
        last,
        user("", "More"),
        assistant("", tool("c")),
        stopped,
    ] {
        running = claude_running(&row, running);
        states.push(running);
    }
    assert_eq!(states, [Some(0), Some(1), Some(2), Some(1), Some(1), Some(0), None, Some(0), Some(1), None]);
}

#[test]
fn a_graph_from_before_subagents_reads_only_them_again() {
    let (dir, mut store) = setup("before-agents");
    let at = now(&store);
    let sub = dir.join(format!("projects/p/{A}/subagents/agent-a11.jsonl"));
    write(&dir.join(format!("projects/p/{A}.jsonl")), &[user(&at, "Build it")]);
    write(&sub, &[user(&at, "Find the cart"), edit(&at, "/none/shop/cart.rs")]);
    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Claude, &dir)]);
        found.into_iter().map(|(agent, path)| ingester.file(store, agent, &path).unwrap()).collect::<Vec<_>>()
    };
    scan(&mut store);
    store
        .conn
        .execute_batch(
            "DELETE FROM edge WHERE src GLOB 'sub*'; DELETE FROM node WHERE kind GLOB 'sub*'; UPDATE source SET size = size - 1 WHERE path LIKE '%agent-a11%';
             DELETE FROM meta WHERE key = 'knows_subagents'; INSERT INTO computer(id, cursor) VALUES ('ben', 7);
             DROP TRIGGER search_ai; DROP TRIGGER search_ad; DROP TRIGGER search_au; DROP TRIGGER change_agents_node_ai;
             CREATE TRIGGER node_ai AFTER INSERT ON node BEGIN INSERT INTO node_fts(rowid, label, body) VALUES (new.rowid, new.label, new.body); END;",
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    assert_eq!(store.cursor("ben").unwrap(), 0, "teammates are asked for theirs");
    assert_eq!(scan(&mut store), [false, true]);
    assert_eq!(scan(&mut store), [false, false], "only once");
    assert_eq!(agents(&store).len(), 1);
    assert_eq!(said_by_agents(&store), ["user: Find the cart"]);
    let hits = |word: &str| -> i64 {
        store.conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH ?1", [word], |r| r.get(0)).unwrap()
    };
    assert_eq!((hits("build"), hits("find")), (2, 0), "a title and a message, and nothing of the sub-agent");
    assert!(column(&store, "SELECT id FROM change").iter().any(|id| id.starts_with("subagent:")), "teammates get it");
    store.conn.execute("UPDATE meta SET value = '0' WHERE key = 'secret_rules'", []).unwrap();
    drop(store);
    let store = Store::open(&dir.join("t.db")).unwrap();
    let found: i64 = store
        .conn
        .query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH 'find OR build'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(found, 2, "also after the index was made again");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_newest_are_read_first_and_a_sub_agent_after_its_session() {
    let (dir, _store) = setup("newest");
    let at =
        |hours: u64| std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000 + hours * 3600);
    let file = |path: String, hours: u64| {
        let path = dir.join(path);
        write(&path, &[json!({"type": "user"})]);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(at(hours)).unwrap();
        path
    };
    let old = file(format!("projects/p/{A}.jsonl"), 1);
    let helper = file(format!("projects/p/{A}/subagents/agent-1.jsonl"), 9);
    let new = file("projects/q/0b5e3c6a-2f1d-4c8e-9a7b-1d2e3f4a5b6c.jsonl".into(), 5);
    // Cline keeps a sub-agent beside its session, and its name can come first.
    let lead = file("cline/s9/s9.messages.json".into(), 3);
    let sub = file("cline/s9/s1.messages.json".into(), 8);
    let mut found = transcripts(&[(Agent::Claude, &dir), (Agent::Cline, &dir.join("cline"))]);
    newest_first(&mut found);
    assert_eq!(found.into_iter().map(|(_, path)| path).collect::<Vec<_>>(), [new, lead, sub, old, helper]);
}
