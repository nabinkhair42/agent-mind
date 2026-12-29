use super::*;

fn store() -> Store {
    Store::open(Path::new(":memory:")).unwrap()
}

fn words(store: &Store) -> Vec<String> {
    store.wishes().unwrap().into_iter().map(|wish| wish.text).collect()
}

#[test]
fn the_top_one_is_next_and_the_order_is_the_persons() {
    let store = store();
    let add = |text| store.add_wish("a", text, "").unwrap();
    let (a, b, c) = (add("a"), add(" b\n"), add("c"));
    assert_eq!(words(&store), ["a", "b", "c"]);
    store.move_wish(&c, Some(&a)).unwrap();
    assert_eq!(words(&store), ["c", "a", "b"]);
    store.move_wish(&c, None).unwrap();
    assert_eq!(words(&store), ["a", "b", "c"]);
    // More often than there is room between two of them.
    for _ in 0..50 {
        store.move_wish(&c, Some(&b)).unwrap();
        store.move_wish(&b, Some(&c)).unwrap();
    }
    assert_eq!(words(&store), ["a", "b", "c"]);
    let before = store.wishes().unwrap();
    store.move_wish(&b, Some(&c)).unwrap();
    assert_eq!(store.wishes().unwrap(), before, "It stands there already.");
}

#[test]
fn a_wish_that_moves_waits_for_whoever_writes_at_that_moment() {
    let file = std::env::temp_dir().join(format!("agentmind-moved-wishes-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let (store, mut other) = (Store::open(&file).unwrap(), Store::open(&file).unwrap());
    let first = store.add_wish("a", "First", "").unwrap();
    store.add_wish("a", "Second", "").unwrap();
    let writes = other.conn.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
    writes.execute("INSERT INTO meta VALUES ('made up', '1')", []).unwrap();
    let moves = std::thread::spawn(move || {
        store.move_wish(&first, None).unwrap();
        words(&store)
    });
    // It has read the list by then, and wants to write.
    std::thread::sleep(std::time::Duration::from_millis(300));
    writes.commit().unwrap();
    assert_eq!(moves.join().unwrap(), ["Second", "First"]);
    drop(other);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn a_wish_survives_a_restart_and_comes_back_after_it_was_deleted() {
    let file = std::env::temp_dir().join(format!("agentmind-wishes-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let id = Store::open(&file).unwrap().add_wish("a", "Sort by price", "").unwrap();
    let store = Store::open(&file).unwrap();
    assert_eq!(words(&store), ["Sort by price"]);
    let before = store.wishes_at().unwrap();
    store.drop_wish(&id).unwrap();
    assert!(words(&store).is_empty() && store.wishes_at().unwrap() > before);
    store.keep_wish(&id, "b", "", "Sort by price and name").unwrap();
    let wish = store.wishes().unwrap().remove(0);
    assert_eq!((&*wish.session, &*wish.text), ("b", "Sort by price and name"));
    drop(store);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn those_of_version_0_8_7_are_kept_and_belong_to_no_session() {
    let file = std::env::temp_dir().join(format!("agentmind-old-wishes-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let old = |sql: &str| {
        let db = Connection::open(&file).unwrap();
        db.execute_batch("CREATE TABLE IF NOT EXISTS wish(id TEXT PRIMARY KEY, project TEXT NOT NULL, text TEXT NOT NULL, writer TEXT NOT NULL, at INTEGER NOT NULL, changed INTEGER NOT NULL, place INTEGER NOT NULL, placed INTEGER NOT NULL) WITHOUT ROWID").unwrap();
        db.execute_batch(sql).unwrap();
    };
    let ids = ["a", "b", "c"].map(|one| one.repeat(32));
    old(&format!(
        "INSERT INTO wish VALUES ('{}', 'local/shop', 'Second', '', 1, 1000, 20, 1000), ('{}', 'local/shop', 'First', 'Cart', 1, 1000, 10, 1000), ('{}', '', '', '', 1, 1000, 30, 1000)",
        ids[0], ids[1], ids[2]
    ));
    let store = Store::open(&file).unwrap();
    let all = store.wishes().unwrap();
    assert_eq!(words(&store), ["First", "Second"]);
    assert!(all.iter().all(|wish| wish.is_sound() && wish.session.is_empty() && wish.project == "local/shop"));
    assert!(!all.iter().any(Wish::may_run) && store.wish_lists().unwrap().is_empty(), "they never run by themselves");
    // An older AgentMind that is still there puts one down, and hears again of one that is gone here.
    store.drop_wish(&ids[0]).unwrap();
    drop(store);
    old(&format!(
        "INSERT INTO wish VALUES ('{}', 'local/shop', 'Second', '', 1, 1000, 20, 1000), ('{}', 'local/shop', 'Third', '', 1, 1000, 30, 1000)",
        ids[0],
        "d".repeat(32)
    ));
    assert_eq!(words(&Store::open(&file).unwrap()), ["First", "Third"]);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn no_secret_and_nothing_empty_or_too_long_is_kept() {
    let store = store();
    let key = format!("ghp_{}", "a1B2".repeat(9));
    let id = store.add_wish("a", &format!("Rotate {key}"), "").unwrap();
    assert!(!words(&store)[0].contains(&key));
    store.keep_wish(&id, "a", "", &format!("Rotate {key} soon")).unwrap();
    assert!(words(&store)[0].ends_with("soon") && !words(&store)[0].contains(&key));
    for bad in [" \n", "/clear", "\u{feff}!ls", &"a".repeat(LONGEST_TASK + 1)] {
        assert!(store.add_wish("a", bad, "").is_err() && store.keep_wish(&id, "a", "", bad).is_err(), "{bad:.9}");
    }
}

/// What each has, given to the other.
fn meet(a: &Store, b: &Store) {
    let (of_a, of_b) = (a.all_wishes().unwrap(), b.all_wishes().unwrap());
    assert!(of_a.iter().chain(&of_b).all(Wish::is_sound));
    of_a.iter().for_each(|wish| b.merge_wish(wish).unwrap());
    of_b.iter().for_each(|wish| a.merge_wish(wish).unwrap());
    assert_eq!(a.all_wishes().unwrap(), b.all_wishes().unwrap());
    assert_eq!(a.wishes_at().unwrap(), b.wishes_at().unwrap());
}

#[test]
fn two_devices_that_were_apart_lose_nothing() {
    let (a, b) = (store(), store());
    let old = a.add_wish("a", "old", "").unwrap();
    let gone = a.add_wish("a", "gone", "").unwrap();
    meet(&a, &b);
    a.add_wish("a", "from a", "").unwrap();
    b.add_wish("a", "from b", "").unwrap();
    // One moves it and the other gives it new words: both count.
    a.move_wish(&old, None).unwrap();
    b.keep_wish(&old, "a", "", "old, with new words").unwrap();
    b.drop_wish(&gone).unwrap();
    b.pause_wishes(&["a"], true).unwrap();
    meet(&a, &b);
    assert_eq!(a.paused_wishes().unwrap(), ["a"]);
    let mut all = words(&a);
    all.sort();
    assert_eq!(all, ["from a", "from b", "old, with new words"]);
    // The later one counts, whoever hears of it first.
    a.keep_wish(&old, "a", "", "first").unwrap();
    a.pause_wishes(&["b", "a"], false).unwrap();
    b.merge_wish(&a.all_wishes().unwrap().into_iter().find(|wish| wish.id == old).unwrap()).unwrap();
    b.keep_wish(&old, "a", "", "second").unwrap();
    meet(&a, &b);
    assert!(words(&a).contains(&"second".to_string()) && !words(&a).contains(&"first".to_string()));
    assert!(b.paused_wishes().unwrap().is_empty());
}

#[test]
fn no_device_brings_back_a_wish_that_went() {
    let (a, b) = (store(), store());
    let id = a.add_wish("a", "Dark icons", "").unwrap();
    meet(&a, &b);
    assert_eq!(take_wish(&a.conn, &id).unwrap().as_deref(), Some("Dark icons"));
    assert_eq!(take_wish(&a.conn, &id).unwrap(), None, "once");
    // Later, on a device that has not heard of it.
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.keep_wish(&id, "a", "", "Light icons").unwrap();
    meet(&a, &b);
    assert!(words(&a).is_empty() && words(&b).is_empty());
    a.keep_wish(&id, "a", "", "Again").unwrap();
    assert!(words(&a).is_empty() && take_wish(&b.conn, &id).unwrap().is_none());
}

#[test]
fn a_wish_that_no_device_can_have_sent_is_not_sound() {
    let store = store();
    store.add_wish("a", "a", "").unwrap();
    let wish = store.wishes().unwrap().remove(0);
    assert!(wish.is_sound());
    for bad in [
        Wish { id: "x' OR 1".into(), ..wish.clone() },
        Wish { id: "pause:b".into(), ..wish.clone() },
        Wish { session: "a b".into(), ..wish.clone() },
        Wish { changed: i64::MAX, ..wish.clone() },
        Wish { placed: -1, ..wish.clone() },
        Wish { place: i64::MIN, ..wish.clone() },
        Wish { text: "a".repeat(LONGEST_TASK + 1), ..wish },
    ] {
        assert!(!bad.is_sound());
    }
}

fn add_session(store: &Store, id: &str, project: &str) {
    let sql =
        "INSERT INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Cart ' || ?1, '', '');";
    store.conn.execute(sql, [id]).unwrap();
    let sql = "INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('project:' || ?1, 'project', ?1, '', '')";
    store.conn.execute(sql, [project]).unwrap();
    let sql = "INSERT INTO edge(src, rel, dst) VALUES ('session:' || ?1, 'in', 'project:' || ?2)";
    store.conn.execute(sql, [id, project]).unwrap();
    let sql =
        "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1 || '.jsonl', 0, ?1, '', '', 0)";
    store.conn.execute(sql, [id]).unwrap();
}

#[test]
fn an_agent_adds_to_its_own_session_and_the_person_has_to_allow_it() {
    let store = store();
    for (id, project) in [("a", "local/shop"), ("b", "local/shop"), ("c", "local/blog")] {
        add_session(&store, id, project);
    }
    store.add_wish("a", "Mine\n## not a heading", "").unwrap();
    store.add_wish("b", "Of the other", "").unwrap();
    store.wish_of_agent("Theirs", "a").unwrap();
    assert!(store.wish_of_agent("Whose?", "").is_err());
    let theirs = store.wishes().unwrap().remove(2);
    assert_eq!((&*theirs.session, &*theirs.writer, theirs.may_run()), ("a", "Cart a", false));
    let read = store.read_wishes("a", "").unwrap();
    assert!(read.contains("> written by: the person, just now") && read.contains("> ## not a heading"), "{read}");
    assert!(read.contains("waits until the person allows it") && !read.contains("Of the other"), "{read}");
    let shop = store.read_wishes("c", "SHOP").unwrap();
    assert!(shop.contains("Theirs") && shop.contains("Of the other") && !shop.contains(&theirs.id), "{shop}");
    assert!(store.read_wishes("", "").unwrap().contains("Name a project"));
    store.allow_wish(&theirs.id).unwrap();
    assert!(store.wishes().unwrap()[2].may_run());
}

#[test]
fn a_deleted_session_takes_its_wishes_along() {
    let mut store = store();
    add_session(&store, "a", "local/shop");
    store.add_wish("a", "a", "").unwrap();
    store.add_wish("b", "b", "").unwrap();
    store.pause_wishes(&["a"], true).unwrap();
    store.delete(&["a".into()]).unwrap();
    assert_eq!(words(&store), ["b"]);
    assert!(store.paused_wishes().unwrap().is_empty() && store.all_wishes().unwrap().iter().all(Wish::is_sound));
}

#[test]
fn only_a_turn_that_ended_well_counts_as_one() {
    let store = store();
    let time = |ago: i64| live::written(now() - ago * 1000).unwrap();
    let said = |session: &str, who: &str, ago: i64| {
        let id = format!("message:{session}:{ago}");
        let sql = "INSERT INTO node(id, kind, label, body, at) VALUES (?1, 'message', ?2, 'words', ?3)";
        store.conn.execute(sql, [&id, who, &time(ago)]).unwrap();
        let sql = "INSERT INTO edge(src, rel, dst, at) VALUES (?1, 'said_in', 'session:' || ?2, ?3)";
        store.conn.execute(sql, [&id, session, &time(ago)]).unwrap();
    };
    let ends = |session: &str, ago: i64| {
        let sql = "INSERT INTO turn_time VALUES ('session:' || ?1, ?2, 1, 1)";
        store.conn.execute(sql, [session, &time(ago)]).unwrap();
    };
    let end = |session: &str, rests: bool| store.last_end(session, rests).unwrap();
    assert_eq!(end("a", true), End::None);
    // Its agent does not write down when a turn ends.
    said("a", "user", 60);
    said("a", "assistant", 20);
    assert!(matches!(end("a", true), End::Well(_)));
    assert_eq!(end("a", false), End::None, "nobody knows whether it was cut off");
    said("a", "assistant", 2);
    assert_eq!(end("a", true), End::None, "it may go on");
    // One that does.
    said("b", "user", 60);
    said("b", "assistant", 50);
    ends("b", 50);
    assert!(matches!(end("b", false), End::Well(_)));
    said("b", "user", 40);
    said("b", "assistant", 30);
    assert_eq!([end("b", true), end("b", false)], [End::None; 2], "that turn has no end yet");
    ends("b", 1);
    assert!(matches!(end("b", false), End::Well(_)));
    crate::turns::stops(&store.conn, "b", crate::turns::Why::Stopped).unwrap();
    assert_eq!(end("b", true), End::Badly);
}

#[test]
fn an_old_wish_follows_its_project_to_a_new_name() {
    let store = store();
    for (id, project) in [("a", "local/shop"), ("b", alone::PROJECT)] {
        let wish = Wish { id: id.repeat(32), project: project.into(), text: id.into(), ..Wish::default() };
        store.merge_wish(&wish).unwrap();
    }
    add_session(&store, "a", "local/shop");
    let projects = || store.wishes().unwrap().into_iter().map(|wish| wish.project).collect::<Vec<_>>();
    moved(&store.conn, "local/shop", "github.com/ann/shop").unwrap();
    assert_eq!(projects()[0], "local/shop", "Another folder still has that name.");
    store.conn.execute("DELETE FROM node", []).unwrap();
    moved(&store.conn, "local/shop", "github.com/ann/shop").unwrap();
    moved(&store.conn, alone::PROJECT, "github.com/ann/shop").unwrap();
    assert_eq!(projects(), ["github.com/ann/shop", alone::PROJECT]);
}
