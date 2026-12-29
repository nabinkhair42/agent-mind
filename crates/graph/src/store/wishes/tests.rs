use super::*;

fn store() -> Store {
    Store::open(Path::new(":memory:")).unwrap()
}

fn add_project(store: &Store, label: &str) {
    let sql = "INSERT INTO node(id, kind, label, body, at) VALUES ('project:' || ?1, 'project', ?1, '', '')";
    store.conn.execute(sql, [label]).unwrap();
}

fn words(store: &Store) -> Vec<String> {
    store.wishes().unwrap().into_iter().map(|wish| wish.text).collect()
}

#[test]
fn the_top_one_is_next_and_the_order_is_the_persons() {
    let store = store();
    let add = |text| store.add_wish("local/shop", text, "").unwrap();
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
fn a_wish_survives_a_restart_and_comes_back_after_it_was_deleted() {
    let file = std::env::temp_dir().join(format!("agentmind-wishes-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let id = Store::open(&file).unwrap().add_wish("local/shop", "Sort by price", "").unwrap();
    let store = Store::open(&file).unwrap();
    assert_eq!(words(&store), ["Sort by price"]);
    let before = store.wishes_at().unwrap();
    store.drop_wish(&id).unwrap();
    assert!(words(&store).is_empty() && store.wishes_at().unwrap() > before);
    store.keep_wish(&id, "local/site", "Sort by price and name").unwrap();
    let wish = store.wishes().unwrap().remove(0);
    assert_eq!((&*wish.project, &*wish.text), ("local/site", "Sort by price and name"));
    drop(store);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn no_secret_and_nothing_empty_or_too_long_is_kept() {
    let store = store();
    let key = format!("ghp_{}", "a1B2".repeat(9));
    let id = store.add_wish("local/shop", &format!("Rotate {key}"), "").unwrap();
    assert!(!words(&store)[0].contains(&key));
    store.keep_wish(&id, "local/shop", &format!("Rotate {key} soon")).unwrap();
    assert!(words(&store)[0].ends_with("soon") && !words(&store)[0].contains(&key));
    assert!(store.add_wish("local/shop", " \n", "").is_err());
    assert!(store.keep_wish(&id, "local/shop", &"a".repeat(LONGEST_TASK + 1)).is_err());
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
    let old = a.add_wish("local/shop", "old", "").unwrap();
    let gone = a.add_wish("local/shop", "gone", "").unwrap();
    meet(&a, &b);
    a.add_wish("local/shop", "from a", "").unwrap();
    b.add_wish("local/shop", "from b", "").unwrap();
    // One moves it and the other gives it new words: both count.
    a.move_wish(&old, None).unwrap();
    b.keep_wish(&old, "local/shop", "old, with new words").unwrap();
    b.drop_wish(&gone).unwrap();
    meet(&a, &b);
    let mut all = words(&a);
    all.sort();
    assert_eq!(all, ["from a", "from b", "old, with new words"]);
    // The later one counts, whoever hears of it first.
    a.keep_wish(&old, "local/shop", "first").unwrap();
    b.merge_wish(&a.all_wishes().unwrap().into_iter().find(|wish| wish.id == old).unwrap()).unwrap();
    b.keep_wish(&old, "local/shop", "second").unwrap();
    meet(&a, &b);
    assert!(words(&a).contains(&"second".to_string()) && !words(&a).contains(&"first".to_string()));
}

#[test]
fn a_wish_that_no_device_can_have_sent_is_not_sound() {
    let store = store();
    store.add_wish("local/shop", "a", "").unwrap();
    let wish = store.wishes().unwrap().remove(0);
    assert!(wish.is_sound());
    for bad in [
        Wish { id: "x' OR 1".into(), ..wish.clone() },
        Wish { changed: i64::MAX, ..wish.clone() },
        Wish { placed: -1, ..wish.clone() },
        Wish { place: i64::MIN, ..wish.clone() },
        Wish { text: "a".repeat(LONGEST_TASK + 1), ..wish },
    ] {
        assert!(!bad.is_sound());
    }
}

#[test]
fn an_agent_adds_and_reads_and_changes_nothing_of_the_person() {
    let store = store();
    let mine = store.add_wish("github.com/ann/shop", "Mine\n## not a heading", "").unwrap();
    let before = store.wishes().unwrap().remove(0);
    for label in ["github.com/ann/shop", "github.com/ann/shop-docs"] {
        add_project(&store, label);
    }
    store.wish_of_agent("Theirs", "github.com/ann/shop", Path::new("/")).unwrap();
    store.wish_of_agent("No project", "", Path::new("/")).unwrap();
    assert!(store.wish_of_agent("Which one?", "ann", Path::new("/")).unwrap_err().to_string().contains("shop-docs"));
    assert!(store.wish_of_agent("None", "nowhere", Path::new("/")).is_err());
    let all = store.wishes().unwrap();
    assert_eq!(all[0], before);
    assert_eq!((all.len(), &*all[0].id, &*all[2].project), (3, &*mine, alone::PROJECT));
    assert!(all[1..].iter().all(|wish| !wish.writer.is_empty()));
    let read = store.read_wishes("SHOP").unwrap();
    assert!(read.contains("> written by: the person, just now") && read.contains("> ## not a heading"), "{read}");
    assert!(!read.contains("No project") && !read.contains(&mine));
}

#[test]
fn a_wish_follows_its_project_to_a_new_name() {
    let store = store();
    store.add_wish("local/shop", "a", "").unwrap();
    store.add_wish(alone::PROJECT, "b", "").unwrap();
    add_project(&store, "local/shop");
    moved(&store.conn, "local/shop", "github.com/ann/shop").unwrap();
    assert_eq!(store.wishes().unwrap()[0].project, "local/shop", "Another folder still has that name.");
    store.conn.execute("DELETE FROM node", []).unwrap();
    moved(&store.conn, "local/shop", "github.com/ann/shop").unwrap();
    moved(&store.conn, alone::PROJECT, "github.com/ann/shop").unwrap();
    let projects: Vec<_> = store.wishes().unwrap().into_iter().map(|wish| wish.project).collect();
    assert_eq!(projects, ["github.com/ann/shop", alone::PROJECT]);
}
