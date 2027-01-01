//! What the mod in Claude Code takes, and when.

use super::*;

#[test]
fn the_claude_plugin_gets_one_message_at_a_time_and_none_twice() {
    let dir = std::env::temp_dir().join(format!("agentmind-claude-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("graph.db")).unwrap();
    let next =
        || claude_next(&store, "a", false).unwrap().map(|m| serde_json::from_str::<serde_json::Value>(&m).unwrap());
    let waiting = || signal(&dir, "a", "waiting").exists();
    let unsure = format!("failed: {UNSURE}");
    assert!(next().is_none() && !waiting());
    for text in ["one", "two", "three", "four"] {
        enqueue(&store, "a", text).unwrap();
    }
    assert!(waiting());
    assert_eq!(
        deliver_to(&store, &[LiveSession { agent: Agent::Claude, ..live("a", None) }], |_, _| Ok(())).unwrap(),
        0
    );

    let one = next().unwrap();
    assert_eq!((one["text"].as_str(), one["asUser"].as_bool()), (Some("one"), Some(true)));
    let id = one["id"].as_i64().unwrap();
    let stopped = "the session was stopped and nobody has sent input since";
    assert!(claude_done(&store, id, "dropped", stopped).unwrap(), "refused for now, so it waits");
    assert!(next().is_none() && !waiting());
    go_on(&store, "a").unwrap();
    assert!(waiting());
    assert_eq!(next().unwrap()["id"], id);
    assert!(!claude_done(&store, id, "sent", "").unwrap());

    let two = next().unwrap()["id"].as_i64().unwrap();
    assert!(!claude_done(&store, two, "dropped", "a hook said no").unwrap());
    assert!(next().is_none(), "the next one could fail the same way");
    go_on(&store, "a").unwrap();
    let three = next().unwrap()["id"].as_i64().unwrap();
    assert_eq!(next().unwrap()["text"], "four", "the plugin restarted while it was sending three");
    claude_done(&store, three, "dropped", "--max-turns limit").unwrap();
    let got = statuses(&store, "a");
    assert_eq!(got[0], "sent");
    assert!(got[1].ends_with("a hook said no"));
    assert_eq!(got[2], unsure, "a late answer does not send it again");
    assert!(waiting(), "four is still on its way");
    store.conn.execute("UPDATE follow_up SET claimed_at = 0", []).unwrap();
    std::fs::write(signal(&dir, "a", "alive"), "").unwrap();
    fail_abandoned(&store, Some(&dir)).unwrap();
    assert_eq!(statuses(&store, "a")[3], "waiting", "a running plugin can wait for a long turn");
    std::fs::remove_file(signal(&dir, "a", "alive")).unwrap();
    fail_abandoned(&store, Some(&dir)).unwrap();
    assert_eq!(statuses(&store, "a")[3], unsure);
    assert!(!waiting());
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_running_claude_turn_gets_only_what_is_meant_for_it() {
    let store = memory();
    let next =
        |busy| claude_next(&store, "a", busy).unwrap().map(|m| serde_json::from_str::<serde_json::Value>(&m).unwrap());
    for text in ["one", "two"] {
        enqueue(&store, "a", text).unwrap();
    }
    assert!(next(true).is_none(), "both wait for the end of the turn");
    let two = queued(&store, "a").unwrap()[1].id;
    send_now(&store, &Homes::default(), "a", two).unwrap();
    let now = next(true).unwrap();
    assert_eq!((now["text"].as_str(), now["now"].as_bool()), (Some("two"), Some(true)));
    let two = || queued(&store, "a").unwrap()[1].clone();
    assert_eq!(two().given, Some(Given::Now));
    claude_done(&store, two().id, "sent", "").unwrap();
    assert_eq!(
        (next(true).is_none(), two().given),
        (true, Some(Given::Now)),
        "Claude reads it only after its present step"
    );
    let one = next(false).unwrap();
    assert_eq!((one["text"].as_str(), one["now"].as_bool()), (Some("one"), Some(false)));
    assert_eq!(two().status, "sent", "its turn is over");
}

#[test]
fn claude_commands_are_those_the_running_mod_wrote_down() {
    let dir = std::env::temp_dir().join(format!("agentmind-commands-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("claude")).unwrap();
    let homes = Homes { data: dir.clone(), ..Homes::default() };
    let names = || commands(&homes, Agent::Claude, "a").into_iter().map(|c| c.name).collect::<Vec<_>>();
    let listed = r#"[{"name":"compact","description":"Shorten","source":"builtin"},{"name":"login","description":"","source":"builtin"},
                     {"name":"release-notes","description":"Write them","source":"user"}]"#;
    std::fs::write(signal(&dir, "a", "commands"), listed).unwrap();
    assert!(names().is_empty(), "the mod does not run");
    std::fs::write(signal(&dir, "a", "alive"), "").unwrap();
    assert_eq!(names(), ["compact", "release-notes"], "nothing that opens a dialog");
    assert!(commands(&homes, Agent::Codex, "a").is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_has_the_commands_that_its_last_session_listed_or_else_the_last_of_any() {
    let data = std::env::temp_dir().join(format!("agentmind-listed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let (shop, tree) = (data.join("shop"), data.join("tree"));
    std::fs::create_dir_all(data.join("claude")).unwrap();
    std::fs::create_dir_all(shop.join(".git/worktrees/tree")).unwrap();
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join(".git"), format!("gitdir: {}", shop.join(".git/worktrees/tree").display())).unwrap();
    let store = Store::open(&data.join("graph.db")).unwrap();
    let ask = |folder: &Path| {
        let found = agents::last_commands(&store, &data, folder, None).unwrap();
        found.into_iter().map(|command| command.name).collect::<Vec<_>>()
    };
    assert!(ask(&shop).is_empty());
    let now = std::time::SystemTime::now();
    let lists = [("a", "old", 40), ("b", "new", 30), ("c", "any", 20)];
    for ((session, name, ago), folder) in lists.into_iter().zip([&shop, &shop, &data]) {
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?1, ?2, '', 0)";
        store.conn.execute(sql, [session, folder.to_str().unwrap()]).unwrap();
        let row =
            |name: &str, builtin: bool| serde_json::json!({ "name": name, "description": "", "builtin": builtin });
        let listed = serde_json::json!([row(name, false), row("login", true)]);
        agents::note_commands(&data, session, &listed).unwrap();
        let file = std::fs::File::options().write(true).open(data.join(format!("claude/{session}.commands"))).unwrap();
        file.set_modified(now - Duration::from_secs(ago)).unwrap();
    }
    // Half a file says nothing, however new it is.
    std::fs::write(data.join("claude/d.commands"), "[{").unwrap();
    assert_eq!([ask(&shop), ask(&tree), ask(&data.join("other"))], [["new"], ["new"], ["any"]]);
    // New task and a finished session take the list of their account first.
    let added = agentmind::accounts::add(&data, crate::Agent::Claude).unwrap();
    let path = added.folder.join("a.jsonl").to_string_lossy().into_owned();
    store.conn.execute("UPDATE source SET path = ?1 WHERE session = 'a'", [&path]).unwrap();
    let of = |account: Option<&Path>| {
        let found = agents::last_commands(&store, &data, &shop, Some(account)).unwrap();
        found.into_iter().map(|command| command.name).collect::<Vec<_>>()
    };
    assert_eq!([of(Some(&added.folder)), of(None)], [["old"], ["new"]]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(data).unwrap();
}
