use super::super::worktrees::*;
use super::*;

/// On a branch that is ahead of main. The last path is a place for a worktree.
fn shop() -> (Temp, PathBuf, PathBuf) {
    let t = Temp::folder();
    t.init("my shöp");
    let shop = Temp(t.0.join("my shöp"));
    shop.put("web/cart.rs", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n");
    shop.put(".gitignore", "*.secret\n");
    shop.commit();
    shop.git(&["checkout", "-q", "-b", "dev"]);
    shop.put("dev.rs", "dev\n");
    shop.commit();
    let (main, root) = (shop.0.clone(), t.0.join("own place/3f2a/my shöp"));
    std::mem::forget(shop); // `t` removes it.
    (t, main, root)
}

fn at(folder: &Path) -> std::mem::ManuallyDrop<Temp> {
    std::mem::ManuallyDrop::new(Temp(folder.to_path_buf()))
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n")
}

#[test]
fn a_worktree_has_a_branch_of_its_own_and_what_was_not_committed() {
    let (_t, main, root) = shop();
    let shop = at(&main);
    shop.git(&["branch", "old", "main"]);
    assert_eq!(starts(&main).unwrap()[0], "refs/heads/dev");
    assert_eq!(starts(&main).unwrap().len(), 3);
    shop.put("web/cart.rs", "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n");
    shop.put("new.rs", "new\n");
    shop.put("key.secret", "x");
    let trap = main.parent().unwrap().join("ran");
    let run = format!("touch '{}'", trap.display());
    shop.put(".git/hooks/post-checkout", format!("#!/bin/sh\n{run}\n"));
    #[cfg(unix)]
    fs::set_permissions(main.join(".git/hooks/post-checkout"), std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .unwrap();
    shop.git(&["config", "filter.trap.smudge", &format!("{run}; cat")]);
    shop.git(&["config", "filter.trap.clean", &format!("{run}; cat")]);
    shop.put(".git/info/attributes", "* filter=trap\n");
    let before = fs::read(main.join(".git/index")).unwrap();

    let place = make(&main.join("web"), "refs/heads/dev", &root, "agentmind/cart-3f2a").unwrap();
    assert!(!trap.exists(), "something of the repository ran");
    assert_eq!(place, root.join("web"));
    assert_eq!(
        (read(root.join("web/cart.rs")).lines().next(), read(root.join("new.rs")).as_str()),
        (Some("ONE"), "new\n")
    );
    assert!(!root.join("key.secret").exists() && root.join("dev.rs").exists());
    assert_eq!(before, fs::read(main.join(".git/index")).unwrap(), "the person's index is not touched");
    assert_eq!(
        branches(&root).unwrap(),
        ("agentmind/cart-3f2a".into(), "dev".into()),
        "compared with where it began, not with main"
    );
    fs::remove_file(main.join(".git/info/attributes")).unwrap();
    let log = shop.git(&["log", "--all", "--reflog", "--format=%s"]);
    assert!(!log.is_empty(), "git still reads the whole history");

    let other = root.parent().unwrap().join("other");
    make(&main, "refs/heads/old", &other, "agentmind/other-1").unwrap();
    assert!(!other.join("new.rs").exists() && !other.join("dev.rs").exists());
    assert!(
        make(&main, "refs/heads/old", &other, "agentmind/other-1")
            .unwrap_err()
            .to_string()
            .starts_with("Git refused: ")
    );
    assert!(make(&main, "refs/heads/none", &other, "agentmind/x").unwrap_err().to_string().contains("no longer there"));
    assert!(make(&main, "--force", &other, "agentmind/x").is_err());
}

#[test]
fn work_comes_back_whole_or_not_at_all() {
    let (_t, main, root) = shop();
    let (shop, tree) = (at(&main), at(&root));
    shop.put("draft.rs", "draft\n");
    make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
    assert!(bring_back(&root, &main).unwrap_err().to_string().contains("already has all"));

    tree.put("web/cart.rs", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nNINE\n");
    tree.commit();
    tree.put("picture.bin", [0u8, 159, 1, 0, 255]);
    fs::remove_file(root.join("dev.rs")).unwrap();
    shop.put("web/cart.rs", "mine\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n");
    assert_eq!(bring_back(&root, &main).unwrap(), 3);
    assert_eq!(read(main.join("web/cart.rs")), "mine\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nNINE\n");
    assert!(!main.join("dev.rs").exists() && fs::read(main.join("picture.bin")).unwrap().len() == 5);
    assert_eq!(shop.git(&["branch", "--show-current"]), "dev");

    tree.put("web/cart.rs", "one\ntwo\nthree\nfour\nfive\nsix\nseven\nEIGHT\nNINE\n");
    tree.put("notes.md", "from the agent\n");
    shop.put("notes.md", "from the person\n");
    let why = bring_back(&root, &main).unwrap_err().to_string();
    assert!(why.starts_with("Nothing was changed") && why.contains("notes.md") && !why.contains("cart.rs"), "{why}");
    assert_eq!(read(main.join("notes.md")), "from the person\n");
    assert!(read(main.join("web/cart.rs")).contains("eight"));
    fs::remove_file(main.join("notes.md")).unwrap();
    assert_eq!(bring_back(&root, &main).unwrap(), 2);
    assert!(read(main.join("web/cart.rs")).contains("EIGHT") && read(main.join("notes.md")) == "from the agent\n");
    assert!(
        fs::read_dir(main.join(".git"))
            .unwrap()
            .flatten()
            .all(|f| !f.file_name().to_string_lossy().starts_with("agentmind"))
    );

    // A worktree that an agent made has no notes of ours.
    let theirs = root.with_file_name("theirs");
    shop.git(&["worktree", "add", "-q", "--detach", theirs.to_str().unwrap()]);
    at(&theirs).put("theirs.rs", "x\n");
    assert_eq!(bring_back(&theirs, &main).unwrap(), 1);
    assert_eq!(read(main.join("theirs.rs")), "x\n");
}

#[test]
fn a_change_of_the_same_size_right_after_a_commit_comes_back() {
    let (_t, main, root) = shop();
    let tree = at(&root);
    make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
    // The time of an inode cannot be set.
    tree.git(&["config", "core.trustctime", "false"]);
    // The commit, its index and the change after it, all in one second.
    let at_once = |path: PathBuf| {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap()
    };
    tree.put("dev.rs", "one\n");
    at_once(root.join("dev.rs"));
    tree.commit();
    tree.put("dev.rs", "two\n");
    at_once(root.join("dev.rs"));
    at_once(root.join(tree.git(&["rev-parse", "--git-path", "index"])));
    assert_eq!(bring_back(&root, &main).unwrap(), 1);
    assert_eq!(read(main.join("dev.rs")), "two\n");
}

#[test]
fn only_what_the_person_was_told_of_is_removed() {
    let (_t, main, root) = shop();
    let (shop, tree) = (at(&main), at(&root));
    make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
    let clean = left(&root).unwrap();
    assert_eq!(clean, Left { files: 0, commits: 0, branch: Some("agentmind/cart".into()) });
    tree.put("new.rs", "x\n");
    let why = remove(&main, &root, &clean).unwrap_err().to_string();
    assert!(why.contains("Something changed") && root.join("new.rs").exists());
    tree.commit();
    tree.put("later.rs", "x\n");
    let seen = left(&root).unwrap();
    assert_eq!((seen.files, seen.commits), (1, 1));
    remove(&main, &root, &seen).unwrap();
    assert!(!root.exists());
    assert_eq!(shop.git(&["log", "-1", "--format=%s", "agentmind/cart"]), "work", "its commits stay on its branch");

    make(&main, "refs/heads/dev", &root, "agentmind/next").unwrap();
    remove(&main, &root, &left(&root).unwrap()).unwrap();
    assert!(!shop.git(&["branch", "--list"]).contains("agentmind/next"), "an empty branch goes too");

    shop.put("draft.rs", "draft\n");
    make(&main, "refs/heads/dev", &root, "agentmind/failed").unwrap();
    tree.put("work.rs", "x\n");
    assert!(undo(&main, &root).is_err() && root.join("work.rs").exists());
    fs::remove_file(root.join("work.rs")).unwrap();
    undo(&main, &root).unwrap();
    assert!(!root.exists() && main.join("draft.rs").exists());

    // Without a branch nothing would keep the commits, so they are counted.
    shop.git(&["worktree", "add", "-q", "--detach", root.to_str().unwrap()]);
    tree.commit();
    assert_eq!(left(&root).unwrap(), Left { files: 0, commits: 1, branch: None });
    // A lock says that somebody needs it, and no force gets past it.
    shop.git(&["worktree", "lock", root.to_str().unwrap()]);
    tree.put("new.rs", "x\n");
    assert!(remove(&main, &root, &left(&root).unwrap()).is_err() && root.join("new.rs").exists());
}

#[cfg(unix)]
#[test]
fn a_worktree_that_could_not_be_filled_leaves_nothing_behind() {
    use std::os::unix::fs::PermissionsExt as _;
    let (_t, main, root) = shop();
    let shop = at(&main);
    shop.put(".worktreeinclude", "*.secret\n");
    shop.commit();
    shop.put("key.secret", "mine");
    fs::set_permissions(main.join("key.secret"), fs::Permissions::from_mode(0o000)).unwrap();
    shop.put("dev.rs", "not committed\n");
    make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap_err();
    assert!(!root.exists());
    assert_eq!(shop.git(&["branch", "--list", "agentmind/*"]), "");
}

#[test]
fn a_long_path_is_no_obstacle() {
    let (_t, main, root) = shop();
    let shop = at(&main);
    let deep = format!("{}/{}/{}.rs", "a".repeat(60), "b".repeat(60), "c".repeat(60));
    shop.git(&["config", "core.longpaths", "true"]);
    shop.put(&deep, "x\n");
    shop.commit();
    make(&main, "refs/heads/dev", &root, "agentmind/deep").unwrap();
    assert!(!shop.git(&["ls-files"]).is_empty() && left(&root).unwrap().files == 0);
    remove(&main, &root, &left(&root).unwrap()).unwrap();
    assert!(!root.exists());
}

#[test]
fn a_removed_worktree_comes_back_with_its_branch_and_never_over_a_folder() {
    let (_t, main, root) = shop();
    let tree = at(&root);
    make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
    assert_eq!(remove(&main, &root, &left(&root).unwrap()).unwrap(), None, "nothing was in it");
    assert_eq!(restore(&main, &root, "agentmind/cart").unwrap_err().to_string(), "Its branch is gone too.");
    assert!(!root.exists());

    make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
    tree.put("page.rs", "page\n");
    tree.commit();
    let branch = remove(&main, &root, &left(&root).unwrap()).unwrap().unwrap();
    fs::create_dir_all(&root).unwrap();
    assert!(restore(&main, &root, &branch).unwrap_err().to_string().contains("in its place"));
    fs::remove_dir(&root).unwrap();
    restore(&main, &root, &branch).unwrap();
    assert_eq!((read(root.join("page.rs")).as_str(), tree.git(&["branch", "--show-current"])), ("page\n", branch));
}

#[test]
fn ignored_files_come_along_when_the_project_lists_them() {
    let (_t, main, root) = shop();
    let (shop, tree) = (at(&main), at(&root));
    // `free.txt` is ignored only from here on, and `out` is a link there.
    shop.git(&["branch", "old"]);
    shop.put(".gitignore", "*.secret\n.env\nnode_modules/\nvendor/\nlocal/\nout/\nfree.txt\n");
    shop.put(".worktreeinclude", "# keys\n.env\nweb/*.secret\nvendor/**/config.json\nloc*/*\nout/\nfree.txt\ndev.rs\nnew.rs\nlink.secret\n!local/not.txt\n");
    shop.commit();
    let ignored = [
        ".env",
        "web/.env",
        "web/key.secret",
        "other.secret",
        "node_modules/a/.env",
        "vendor/a/config.json",
        "vendor/a/big.js",
        "local/a.txt",
        "local/not.txt",
        "out/a.txt",
        "free.txt",
    ];
    for path in ignored.into_iter().chain(["new.rs"]) {
        shop.put(path, "mine");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(main.join("other.secret"), main.join("link.secret")).unwrap();
    make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
    let came: Vec<_> = ignored.into_iter().filter(|path| root.join(path).exists()).collect();
    assert_eq!(
        came,
        [".env", "web/.env", "web/key.secret", "vendor/a/config.json", "local/a.txt", "out/a.txt", "free.txt"]
    );
    assert!(root.join("link.secret").symlink_metadata().is_err(), "a link can lead anywhere");
    assert_eq!(left(&root).unwrap().files, 1, "only new.rs, which is not committed in the project either");
    fs::remove_file(root.join("new.rs")).unwrap();

    tree.put("page.rs", "page\n");
    tree.commit();
    let branch = remove(&main, &root, &left(&root).unwrap()).unwrap().unwrap();
    restore(&main, &root, &branch).unwrap();
    assert_eq!(read(root.join(".env")), "mine");
    #[cfg(unix)]
    {
        let beside = main.parent().unwrap();
        let away = beside.join("away");
        fs::create_dir(&away).unwrap();
        shop.git(&["worktree", "add", "-q", "../side", "old"]);
        let side = at(&beside.join("side"));
        std::os::unix::fs::symlink(&away, side.0.join("out")).unwrap();
        side.commit();
        let other = root.with_file_name("other");
        make(&main, "refs/heads/old", &other, "agentmind/other").unwrap();
        assert_eq!(fs::read_dir(&away).unwrap().count(), 0, "nothing is written through a link of the branch");
        assert!(other.join("web/key.secret").exists() && !other.join("free.txt").exists());
        assert_eq!(left(&other).unwrap().files, 0);
    }

    fs::File::create(main.join("local/large")).unwrap().set_len((1 << 30) + 1).unwrap();
    let much = root.with_file_name("much");
    let why = make(&main, "refs/heads/dev", &much, "agentmind/much").unwrap_err().to_string();
    assert!(why.contains("more than 1 GB") && !much.exists(), "{why}");
    assert_eq!(shop.git(&["branch", "--list", "agentmind/much"]), "");
}

/// Issue 119: work counts as in the base after a merge, a rebase and a squash.
#[test]
fn committed_work_is_found_in_the_base_however_it_came_there() {
    let t = Temp::repo();
    t.put("a.txt", "one\n");
    t.commit();
    t.git(&["switch", "-q", "-c", "fix"]);
    let merged = || crate::merged(&t.0).unwrap();
    assert_eq!(merged(), Some(true), "nothing new");
    t.put("a.txt", "one\ntwo\n");
    t.commit();
    t.put("b.txt", "three\n");
    let fix = t.commit();
    assert_eq!(merged(), Some(false));

    t.git(&["switch", "-q", "main"]);
    t.put("c.txt", "other\n");
    t.commit();
    t.git(&["merge", "-q", "--squash", "fix"]);
    t.git(&["commit", "-q", "-m", "squashed"]);
    t.git(&["switch", "-q", "fix"]);
    assert_eq!(merged(), Some(true), "squashed");

    t.git(&["switch", "-q", "main"]);
    t.git(&["reset", "-q", "--hard", "HEAD~1"]);
    t.git(&["cherry-pick", "main..fix"]);
    t.git(&["switch", "-q", "fix"]);
    assert_eq!(merged(), Some(true), "rebased");

    t.git(&["switch", "-q", "main"]);
    t.git(&["reset", "-q", "--hard", "HEAD~2"]);
    t.git(&["merge", "-q", "--no-edit", &fix]);
    t.git(&["switch", "-q", "fix"]);
    assert_eq!(merged(), Some(true), "merged");
    t.put("d.txt", "more\n");
    t.commit();
    assert_eq!(merged(), Some(false));
}
