use super::{direct, open, session, until, work};
use agentmind_engine::app::{Choice, Counted, LARGEST_EDIT_THERE, Link, Pictured, Saved, Way, What};
use agentmind_engine::graph::Place;
use agentmind_engine::pictures::{self, Picture};
use std::fs;
use std::path::Path;

pub fn files_cross(root: &Path) {
    println!("Pictures and files:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    let (png, there) = (&b"\x89PNG\r\n\x1a\n"[..], format!("session:@1/{}", session(2)));
    work(&ben.folders.claude, 2, 1);
    let picture = r#"{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}}"#;
    let step = [
        ("assistant", r#"{"type":"tool_use","id":"look","name":"Read","input":{"file_path":"/none/shot.png"}}"#.into()),
        ("user", format!(r#"{{"type":"tool_result","tool_use_id":"look","content":[{picture}]}}"#)),
    ];
    let step = step.map(|(who, part): (_, String)| {
        format!(r#"{{"type":"{who}","timestamp":"2026-01-02T03:04:06.500Z","cwd":"/made/up","message":{{"content":[{part}]}}}}"#) + "\n"
    });
    let row = step.concat()
        + &format!(
            r#"{{"type":"user","timestamp":"2026-01-02T03:04:07Z","cwd":"/made/up","message":{{"content":[{{"type":"text","text":"made up look"}},{picture}]}}}}"#
        )
        + "\n";
    let transcript = ben.folders.claude.join(format!("projects/shop/{}.jsonl", session(2)));
    fs::write(&transcript, fs::read_to_string(&transcript).unwrap() + &row).unwrap();
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("both are online", 20, || {
        ana.link() == Some(Link::Online) && ana.app.takes_files(&there).is_ok() && ana.sees(2, 0)
    });

    let key = || {
        ana.app
            .messages(&there, Place::Latest)
            .ok()?
            .messages
            .iter()
            .find(|m| m.body.contains("made up look"))
            .map(|m| m.key)
    };
    until("the message with a picture is here", 10, || key().is_some());
    let shown =
        || matches!(&ana.app.pictures(key().unwrap()).unwrap().unwrap()[..], [Picture::Bytes(bytes)] if bytes == png);
    assert!(shown());
    // Only that computer knows of the pictures that came back there.
    let (message, all) = (key().unwrap(), ana.app.pictured(&there).unwrap());
    assert!(all.ends_with(&[Pictured::Ask(message), Pictured::Sent { message, count: 1 }]), "{all:?}");
    let step = Pictured::Step { owner: there.clone(), step: "look".into(), count: 1 };
    assert_eq!(ana.app.pictured_before(message).unwrap(), [step]);
    assert_eq!(ana.app.step_pictures(&there, "look").unwrap().len(), 1);

    let folders = ben.folders.clone();
    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    assert!(shown());
    let log = root.join("run 1.log");
    fs::write(&log, "made up lines").unwrap();
    let (copy, file) = (ana.app.keep_picture(png).unwrap().unwrap(), ana.app.keep_file(&log).unwrap());
    ana.app.send(&there, &pictures::with(&format!("Read @{file} please"), &[copy]), &Choice::default()).unwrap();
    fs::remove_file(&log).unwrap();
    drop(ana);
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    until("the follow-up is there", 20, || {
        !ben.queue(2, false).is_empty() && ana.queue(2, true)[0].1 == Some(Way::There)
    });
    let texts = || -> Vec<String> {
        let store = agentmind::store::Store::open(&folders.graph()).unwrap();
        let mut stmt = store.conn.prepare("SELECT text FROM follow_up ORDER BY id").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let got = texts();
    assert_eq!(got.len(), 1);
    let (words, copies) = pictures::taken(&got[0]);
    let named = words.split(['@', ' ']).find(|word| word.ends_with("-run_1.log")).unwrap();
    assert!([named, &copies[0]].into_iter().all(|path| Path::new(path).starts_with(&folders.data)), "{got:?}");
    assert_eq!((fs::read(named).unwrap(), fs::read(&copies[0]).unwrap()), (b"made up lines".to_vec(), png.to_vec()));

    let copy = ana.app.keep_picture(png).unwrap().unwrap();
    ana.app.send(&there, &pictures::with("And this", &[copy]), &Choice::default()).unwrap();
    until("the second one is there", 10, || texts().len() == 2);
    let (words, copies) = pictures::taken(&texts()[1]);
    assert_eq!((words.as_str(), fs::read(&copies[0]).unwrap()), ("And this", png.to_vec()));
}

pub fn files_open(root: &Path) {
    println!("Files of a session:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    let (shop, there) = (root.join("shop"), format!("session:@1/{}", session(2)));
    fs::create_dir_all(shop.join("docs")).unwrap();
    let png = &b"\x89PNG\r\n\x1a\n"[..];
    for (name, bytes) in [
        ("cart.rs", &b"let total = 1;\nlet password = \"hunter2-made-up-9f8e7d\";\n"[..]),
        ("docs/guide.md", b"See cart.rs"),
        ("shop.png", png),
    ] {
        fs::write(shop.join(name), bytes).unwrap();
    }
    fs::write(root.join("outside.rs"), "made up").unwrap();
    // Whole at once, because the engine reads it the moment it is there.
    let at = serde_json::to_string(&shop).unwrap();
    work(&root.join("draft"), 2, 1);
    let written = fs::read_to_string(root.join("draft/projects/shop").join(format!("{}.jsonl", session(2)))).unwrap();
    let project = ben.folders.claude.join("projects/shop");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(format!("{}.jsonl", session(2))), written.replace("\"/made/up\"", &at)).unwrap();
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("both are online", 20, || {
        ana.link() == Some(Link::Online) && ana.app.takes_files(&there).is_ok() && ana.sees(2, 0)
    });

    fs::write(shop.join(".env"), "made up").unwrap();
    let list = || {
        ana.app.session_files(&there).map(|mut all| {
            all.sort();
            all
        })
    };
    assert_eq!(list().unwrap(), [".env", "cart.rs", "docs/guide.md", "shop.png"]);
    let find = |from: &str, path: &str| ana.app.find_file(&there, from, path).unwrap();
    assert_eq!(find("docs/guide.md", "../cart.rs").as_deref(), Some("cart.rs"));
    let opened = |path: &str| ana.app.open_file(&there, path, None).unwrap();
    let file = opened("cart.rs");
    assert!(file.what == What::Text { cut: false } && !String::from_utf8(file.bytes).unwrap().contains("hunter2"));
    assert_eq!(opened("shop.png").what, What::Picture);
    fs::write(root.join("key.pem"), "made up").unwrap();
    for not in ["../outside.rs", "../key.pem", &root.join("outside.rs").to_string_lossy()] {
        assert_eq!(find("", not), None, "{not}");
        assert!(
            matches!(opened(not).what, What::Nothing(why) if why.contains("Outside of the shared folder")),
            "{not}"
        );
    }

    fs::create_dir_all(shop.join(".tool")).unwrap();
    fs::write(shop.join(".tool/plan"), "made up").unwrap();
    let ignored = |open: &[String]| ana.app.session_ignored(&there, open).unwrap();
    assert_eq!(ignored(&[]), [".tool/"]);
    assert_eq!(ignored(&[".tool".into()]), [".tool/", ".tool/plan"]);
    let keys = String::from_utf8(opened(".env").bytes).unwrap();
    assert!(keys.contains("[secret removed: value]") && !keys.contains("made up"), "{keys}");
    assert_eq!(find("", &shop.join("cart.rs").to_string_lossy()).as_deref(), Some("cart.rs"));
    assert_eq!(find("docs/guide.md", "../shop.png").as_deref(), Some("shop.png"));
    let file = ana.app.open_file(&there, "cart.rs", None).unwrap();
    let text = String::from_utf8(file.bytes).unwrap();
    assert!(
        file.what == What::Text { cut: false } && text.contains(" let total = 1;\n") && !text.contains("hunter2"),
        "{text}"
    );
    assert_eq!(ana.app.open_file(&there, "cart.rs", file.stamp).unwrap().what, What::Same);
    let picture = ana.app.open_file(&there, "shop.png", None).unwrap();
    assert_eq!((picture.what, &picture.bytes[..]), (What::Picture, png));
}

/// Only what crosses the connection. That the writing itself is right is in `files::change` of the engine, and the trash of
/// the system is never called here, because it would put a made-up file into the person's own Trash.
pub fn files_change(root: &Path) {
    println!("Files of a session on another device change:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    let (shop, there) = (root.join("shop"), format!("session:@1/{}", session(2)));
    fs::create_dir_all(shop.join(".git")).unwrap();
    fs::write(shop.join(".git/HEAD"), "made up").unwrap();
    fs::write(shop.join("cart.rs"), "let total = 1;\n").unwrap();
    fs::write(shop.join(".env"), "KEY=made-up\n").unwrap();
    fs::write(root.join("outside.rs"), "made up").unwrap();
    let at = serde_json::to_string(&shop).unwrap();
    work(&root.join("draft"), 2, 1);
    let written = fs::read_to_string(root.join("draft/projects/shop").join(format!("{}.jsonl", session(2)))).unwrap();
    let project = ben.folders.claude.join("projects/shop");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(format!("{}.jsonl", session(2))), written.replace("\"/made/up\"", &at)).unwrap();
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("both are online", 20, || {
        ana.link() == Some(Link::Online) && ana.app.takes_files(&there).is_ok() && ana.sees(2, 0)
    });

    assert_eq!(ana.app.make_folder(&there, "docs/deep"), Ok(()));
    assert_eq!(ana.app.make_file(&there, "docs/deep/guide.md"), Ok(()));
    assert!(shop.join("docs/deep/guide.md").is_file());
    assert!(ana.app.make_file(&there, "docs/deep/guide.md").unwrap_err().contains("already"));
    assert_eq!(ana.app.move_file(&there, "docs/deep/guide.md", "docs/guide.md"), Ok(()));
    assert!(shop.join("docs/guide.md").is_file() && !shop.join("docs/deep/guide.md").exists());

    assert_eq!(ana.app.copies_files(&there), Ok(()));
    assert_eq!(ana.app.copy_file(&there, "docs/guide.md", "docs").as_deref(), Ok("docs/guide copy.md"));
    assert_eq!(ana.app.copy_file(&there, "docs", "").as_deref(), Ok("docs copy"));
    assert!(shop.join("docs copy/guide copy.md").is_file());
    fs::remove_file(shop.join("docs/guide copy.md")).unwrap();

    let open = ana.app.edit_file(&there, "cart.rs").unwrap();
    assert_eq!(open.text, "let total = 1;\n");
    let saved = ana.app.save_file(&there, "cart.rs", "let total = 2;\n", open.stamp).unwrap();
    assert_eq!(fs::read_to_string(shop.join("cart.rs")).unwrap(), "let total = 2;\n");
    // The agent writes while the person types, and nothing of theirs goes over it.
    fs::write(shop.join("cart.rs"), "let total = 3;\n").unwrap();
    assert_eq!(ana.app.save_file(&there, "cart.rs", "mine\n", open.stamp), Ok(Saved::Changed));
    assert_eq!(ana.app.save_file(&there, "cart.rs", "mine\n", stamp(&saved)), Ok(Saved::Changed));
    assert_eq!(fs::read_to_string(shop.join("cart.rs")).unwrap(), "let total = 3;\n");

    // An empty one is known by its size, and can be written in.
    assert_eq!(ana.app.open_file(&there, "docs/guide.md", None).unwrap().stamp.map(|(_, size)| size), Some(0));
    let empty = ana.app.edit_file(&there, "docs/guide.md").unwrap();
    assert!(matches!(ana.app.save_file(&there, "docs/guide.md", "made up\n", empty.stamp), Ok(Saved::Done(_))));

    assert_eq!(ana.app.count_files(&there, "docs"), Ok(Counted { files: 1, more: false }));
    // What a menu asks before it is drawn, without a word to the other device.
    assert_eq!(ana.app.writes_files(&there), Ok(()));
    // A file of another device travels in one question, so its limit is the smaller one and the sentence names it.
    fs::write(shop.join("big.rs"), vec![b'x'; LARGEST_EDIT_THERE as usize + 1]).unwrap();
    assert!(ana.app.edit_file(&there, "big.rs").unwrap_err().contains("256 KB"));

    // The values of a file that can hold keys never leave the device that has it.
    assert!(ana.app.edit_file(&there, ".env").unwrap_err().contains("can hold keys"));
    assert_eq!(fs::read_to_string(shop.join(".env")).unwrap(), "KEY=made-up\n");
    for not in ["../outside.rs", ".git/HEAD", &root.join("outside.rs").to_string_lossy()] {
        assert!(ana.app.edit_file(&there, not).is_err(), "{not}");
        assert!(ana.app.make_file(&there, not).is_err(), "{not}");
        assert!(ana.app.trash_file(&there, not).is_err(), "{not}");
        assert!(ana.app.count_files(&there, not).is_err(), "{not}");
        assert!(ana.app.move_file(&there, "cart.rs", not).is_err(), "{not}");
        assert!(ana.app.copy_file(&there, not, "docs").is_err(), "{not}");
        assert!(ana.app.copy_file(&there, "cart.rs", not).is_err(), "{not}");
    }
    assert_eq!(fs::read_to_string(root.join("outside.rs")).unwrap(), "made up");
    assert_eq!(fs::read_to_string(shop.join(".git/HEAD")).unwrap(), "made up");
}

fn stamp(saved: &Saved) -> (std::time::SystemTime, u64) {
    match saved {
        Saved::Done(stamp) => *stamp,
        Saved::Changed => panic!("it was saved"),
    }
}
