use super::*;

#[test]
fn a_file_is_found_as_a_text_names_it_and_one_with_keys_only_in_the_project() {
    let root = std::env::temp_dir().join(format!("agentmind-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (shop, folder) = (root.join("shop"), root.join("shop").join("web"));
    for path in [
        "shop/.git/HEAD",
        "shop/web/src/cart.rs",
        "shop/web/docs/guide.md",
        "shop/money.rs",
        "shop/web/key.pem",
        "notes.rs",
        "key.pem",
        "auth.json",
        ".tool/plan.md",
        ".tool/login.json",
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), "made up").unwrap();
    }
    let whole = |path: &str| root.join(path).to_string_lossy().into_owned();
    let real = |path: &str| Some(plain(root.join(path).canonicalize().unwrap()).to_string_lossy().replace('\\', "/"));
    let named = |from: &str, path: &str| find_from(&folder, from, path);
    let cart = Some("src/cart.rs".to_string());
    for path in [
        "src/cart.rs",
        "./src/cart.rs",
        "src/../src/cart.rs",
        &whole("shop/web/src/cart.rs"),
        &shop.canonicalize().unwrap().join("web/src/cart.rs").to_string_lossy(),
        "web/src/cart.rs",
    ] {
        assert_eq!(named("", path), cart, "{path}");
    }
    assert_eq!([named("docs/guide.md", "../src/cart.rs"), named("docs/guide.md", "src/cart.rs")], [cart.clone(), cart]);
    assert_eq!([named("", "money.rs"), named("", "../money.rs")], [real("shop/money.rs"), real("shop/money.rs")]);
    assert_eq!(
        [named("", "../../notes.rs"), named("", &whole("notes.rs")), named("", &whole(".tool/plan.md"))],
        [real("notes.rs"), real("notes.rs"), real(".tool/plan.md")]
    );
    assert_eq!(named("", "key.pem").as_deref(), Some("key.pem"), "the person's own project");
    for bad in [
        "../../key.pem",
        "../../auth.json",
        &whole(".tool/login.json"),
        "src",
        "none.rs",
        "",
        "//evil.example/a.rs",
        r"\\evil.example\a.rs",
    ] {
        assert_eq!(named("", bad), None, "{bad}");
    }
    assert!(
        text(&folder, &whole("key.pem")).unwrap_err().contains("can hold keys")
            && text(&folder, &whole("gone.rs")).unwrap_err().contains("no longer there")
    );
    assert!(text(&folder, &whole("notes.rs")).unwrap().text.contains("made up"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("notes.rs"), folder.join("link.rs")).unwrap();
        std::os::unix::fs::symlink(root.join("key.pem"), root.join("shown.rs")).unwrap();
        assert_eq!(
            [named("", "link.rs"), named("", &whole("shown.rs"))],
            [None, None],
            "a link does not say where it leads"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn another_device_gets_all_below_the_folder_and_nothing_outside_of_it() {
    let root = std::env::temp_dir().join(format!("agentmind-shared-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let web = root.join("shop").join("web");
    for (path, words) in [
        ("shop/.git/config", "made up"),
        ("shop/money.rs", "made up"),
        ("shop/web/cart.rs", "made up"),
        ("shop/web/docs/guide.md", "made up"),
        ("shop/web/.env", "PORT=zebrafish"),
        ("notes.rs", "made up"),
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), words).unwrap();
    }
    #[cfg(unix)]
    for (from, to) in [("../../notes.rs", "out.rs"), ("..", "up"), ("docs", "more")] {
        std::os::unix::fs::symlink(from, web.join(to)).unwrap();
    }
    let opens = |path: &str| match opened_there(&web, path, None).what {
        What::Text { .. } => Ok(()),
        What::Nothing(why) => Err(why),
        _ => panic!("{path}"),
    };
    let whole = |path: &str| root.join(path).to_string_lossy().into_owned();
    for (path, found) in [
        ("cart.rs", "cart.rs"),
        (".env", ".env"),
        ("docs/guide.md", "docs/guide.md"),
        (&*whole("shop/web/cart.rs"), "cart.rs"),
        #[cfg(unix)]
        ("more/guide.md", "more/guide.md"),
    ] {
        assert_eq!((opens(path), find_there(&web, "", path).as_deref()), (Ok(()), Some(found)), "{path}");
    }
    let env = String::from_utf8(opened_there(&web, ".env", None).bytes).unwrap();
    assert!(env.contains("PORT=[secret removed: value]") && !env.contains("zebrafish"), "{env}");
    for not in ["../money.rs", "docs/../../money.rs", "../.git/config", "", &whole("notes.rs"), &whole("shop/money.rs")]
    {
        assert_eq!((opens(not), find_there(&web, "", not)), (Err(OUTSIDE.into()), None), "{not}");
    }
    for not in ["out.rs", "up/money.rs", "gone.rs"] {
        assert!(opens(not).is_err() && find_there(&web, "", not).is_none(), "{not}");
    }
    assert_eq!(find_there(&web, "docs/guide.md", "../cart.rs").as_deref(), Some("cart.rs"));
    assert_eq!(find_there(&web, "", "web/cart.rs").as_deref(), Some("cart.rs"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_device_that_keeps_time_less_exactly_does_not_get_a_file_again() {
    let root = std::env::temp_dir().join(format!("agentmind-stamp-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = std::fs::File::create(root.join("plan.md")).unwrap();
    std::io::Write::write_all(&mut &file, b"made up").unwrap();
    file.set_modified(UNIX_EPOCH + Duration::new(1_800_000_000, 123_456_789)).unwrap();
    // What Windows makes of that time.
    let known = Some((UNIX_EPOCH + Duration::new(1_800_000_000, 123_456_700), 7));
    let again = opened(&root, "plan.md", known);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!((again.stamp, again.what), (known, What::Same));
}

#[test]
fn every_value_is_covered_in_a_file_that_can_hold_keys() {
    let root = std::env::temp_dir().join(format!("agentmind-covered-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let shown = |path: &str, words: &str| {
        std::fs::write(root.join(path), words).unwrap();
        let whole = |diff: Diff| diff.text.lines().skip(3).map(|line| line[1..].to_string()).collect::<Vec<_>>();
        let raw = whole(uncovered(&root, path).unwrap());
        assert_eq!(raw, words.lines().collect::<Vec<_>>(), "{path}");
        let once = text(&root, path).unwrap();
        assert_eq!(covered(path, once.clone()), once, "covering it again changes nothing");
        whole(once)
    };
    const GONE: &str = "[secret removed: value]";
    assert_eq!(
        shown(".env.local", "PORT=3000\nexport COLOR = \"red\"\n\nEMPTY=\n# OLD=blue\n# plain words\nabCd=\nabCd==\n"),
        [
            &*format!("PORT={GONE}"),
            &*format!("export COLOR = {GONE}"),
            "",
            "EMPTY=",
            &*format!("# OLD={GONE}"),
            GONE,
            GONE,
            GONE,
        ]
    );
    assert_eq!(
        shown("credentials.json", "{\n  \"shop\": {\n    \"color\": \"red\",\n    \"a b\": 1\n  }\n}\n"),
        ["{", "  \"shop\": {", &*format!("    \"color\": {GONE}"), &*format!("    {GONE}"), "  }", "}"]
    );
    assert_eq!(shown("key.pem", "made up\nPORT=3000\n"), [GONE, GONE]);
    assert_eq!(shown("notes.txt", "PORT=3000\n"), ["PORT=3000"], "only by its name");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("key.pem", root.join("link.md")).unwrap();
        assert!(!text(&root, "link.md").unwrap().text.contains("made up"), "a link to one");
    }
    std::fs::remove_dir_all(root).unwrap();
}
