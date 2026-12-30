use super::*;
use crate::ui::Shared;
// The kit has a `test` of its own.
use core::prelude::v1::test;

#[gpui_kit::test]
fn what_was_asked_for_one_session_does_not_come_to_another(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-switch-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    cx.update(gpui_kit::init);
    let away = |id: &str| Source {
        of: Of::Session(id.into()),
        place: Place::Elsewhere { why: "It is away.".into(), reconnect: Some("made-up".into()) },
        commit: None,
    };
    let (changes, cx) =
        cx.add_window_view(|window, cx| Changes::new(shared.backend.clone(), Layout::default(), window, cx));
    changes.update_in(cx, |changes, window, cx| {
        // A file can be clicked before the session was read.
        changes.show_file("cart.rs".into(), None, window, cx);
        changes.show(away("a"), window, cx);
        assert!(changes.wanted.is_some());
        changes.reconnect("made-up".into(), cx);
    });
    cx.run_until_parked();
    assert!(changes.read_with(cx, |changes, _| matches!(changes.reconnecting, Some(Err(_)))));
    changes.update_in(cx, |changes, window, cx| {
        changes.reconnect("made-up".into(), cx);
        changes.show(away("b"), window, cx);
    });
    cx.run_until_parked();
    assert!(changes.read_with(cx, |changes, _| changes.reconnecting.is_none() && changes.wanted.is_none()));
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn what_was_read_stays_while_its_device_is_away(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-away-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    cx.update(gpui_kit::init);
    let source = |place| Source { of: Of::Session("session:a".into()), place, commit: None };
    let away = || Place::Elsewhere { why: "It is away.".into(), reconnect: None };
    let (changes, cx) =
        cx.add_window_view(|window, cx| Changes::new(shared.backend.clone(), Layout::default(), window, cx));
    changes.update_in(cx, |changes, window, cx| {
        changes.show(source(away()), window, cx);
        assert!(!changes.holds(), "nothing was read yet");
        changes.source = Some(source(Place::Here));
        (changes.shown, changes.outdated) = (Some(Ok(Rc::default())), false);
        changes.show(source(away()), window, cx);
        assert!(changes.holds() && !changes.reading);
        assert_eq!(changes.reads(1), Some(Err("It is away.".into())), "nothing else can be compared");
        changes.choose(Compare::Uncommitted, window, cx);
        assert!(changes.holds() && changes.compare == Compare::Branch);
        changes.show(source(Place::Here), window, cx);
        assert!(changes.holds() && changes.reading, "it is read again");
        // Behind another tab only the size is read.
        changes.turn(false);
        changes.size = Some(Size { files: 7, added: 9, removed: 2 });
        changes.read(window, cx);
        assert_eq!(changes.count(), 7);
    });
    cx.run_until_parked();
    assert!(changes.read_with(cx, |changes, _| changes.failed.is_none() && changes.count() == 7));
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_session_without_its_folder_shows_what_it_committed_and_says_why(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("agentmind-own-{}", std::process::id()));
    let (shop, gone) = (root.join("shop"), root.join("gone"));
    std::fs::create_dir_all(&shop).unwrap();
    let git = |args: &str| {
        let out = std::process::Command::new("git").args(args.split(' ')).current_dir(&shop).output().unwrap();
        assert!(out.status.success(), "git {args}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    git("init -q -b main");
    let commit = |file: &str| {
        std::fs::write(shop.join(file), "one\n").unwrap();
        git("add .");
        git("-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q -m work");
        git("rev-parse --short HEAD")
    };
    commit("readme.md");
    let id = commit("cart.rs");
    std::fs::write(shop.join("other.rs"), "of somebody else\n").unwrap();

    let shared = Shared::made_up(root.join("data"), cx);
    let mut store = agentmind::store::Store::open(&root.join("data/graph.db")).unwrap();
    // As the reader writes a path on Windows: `c:/app`.
    let path = |folder: &std::path::Path| {
        let mut path = folder.to_string_lossy().replace('\\', "/");
        path[..1].make_ascii_lowercase();
        path
    };
    let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/none/a.jsonl', 0, 'a', ?1, '', 0)";
    store.conn.execute(sql, [path(&gone)]).unwrap();
    store.set_meta(&format!("worktree:{}", path(&gone)), &path(&shop)).unwrap();
    let tx = store.conn.transaction().unwrap();
    for (rel, node, label) in [("committed", "commit", format!("{id} work")), ("edited", "file", "cart.rs".into())] {
        let at = "2026-01-02T03:04:05Z";
        agentmind::store::put_node(&tx, &format!("{node}:x"), node, &label, "", at).unwrap();
        agentmind::store::put_edge(&tx, "session:a", rel, &format!("{node}:x"), at).unwrap();
    }
    tx.commit().unwrap();
    drop(store);

    let of = Of::Session("session:a".into());
    let list = |compare: Compare| read::list(&shared.backend, &of, &compare, &Default::default());
    let (mut shown, wanted) = list(Compare::Branch).unwrap();
    assert_eq!(shown.own.as_deref(), Some(words::instead(app::GONE).as_str()));
    assert_eq!(shown.files.iter().map(|file| file.row.name.as_str()).collect::<Vec<_>>(), ["cart.rs"]);
    read::fill(&mut shown, &wanted, &shared.backend, &of, &Compare::Branch).unwrap();
    assert!(shown.own.is_some() && shown.files[0].body == read::Body::Lines);
    assert_eq!(list(Compare::Uncommitted).err().as_deref(), Some(app::GONE), "only All changes has another way");
    let _ = std::fs::remove_dir_all(root);
}
