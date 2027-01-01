use super::*;

fn read(place: &Path) -> String {
    std::fs::read_to_string(place).expect("it is there")
}

fn read_bytes(place: &Path) -> Vec<u8> {
    std::fs::read(place).expect("it is there")
}

/// Made-up files under a made-up folder. Never a real project of the person.
fn made_up(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("agentmind-change-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("shop");
    std::fs::create_dir_all(folder.join(".git")).expect("a made-up folder can be made");
    std::fs::write(folder.join(".git").join("HEAD"), "made up").expect("a made-up file can be written");
    folder
}

#[test]
fn nothing_is_written_outside_of_the_folder_or_in_git() {
    let folder = made_up("border");
    let beside = folder.parent().expect("it has one").join("other");
    std::fs::create_dir_all(&beside).expect("it can be made");
    for path in ["../other/a.rs", "/etc/hosts", ".git/hooks/pre-commit", ".GIT/x", ".git./x", "a/../../b.rs", ""] {
        assert!(make_file(&folder, path).is_err(), "{path}");
        assert!(make_folder(&folder, path).is_err(), "{path}");
        assert!(move_file(&folder, "a.rs", path).is_err(), "{path}");
        assert!(edit(&folder, path).is_err(), "{path}");
        assert!(trash(&folder, path).is_err(), "{path}");
    }
    assert!(!beside.join("a.rs").exists());
    assert!(folder.join(".git").join("HEAD").is_file());
}

#[test]
fn a_new_file_never_goes_over_one_that_is_there() {
    let folder = made_up("new");
    assert_eq!(make_file(&folder, "src/deep/cart.rs"), Ok(()), "the folders on the way are made");
    assert!(folder.join("src").join("deep").join("cart.rs").is_file());
    assert_eq!(make_file(&folder, "src/deep/cart.rs"), Err(OVER.into()));
    assert_eq!(make_folder(&folder, "src/deep"), Err(OVER.into()));
    assert_eq!(make_folder(&folder, "src/other"), Ok(()));
}

#[test]
fn a_move_keeps_what_is_in_the_way_and_lets_a_change_of_case_through() {
    let folder = made_up("move");
    make_file(&folder, "a.rs").expect("it can be made");
    make_file(&folder, "b.rs").expect("it can be made");
    std::fs::write(folder.join("a.rs"), "one").expect("it can be written");
    assert_eq!(move_file(&folder, "a.rs", "b.rs"), Err(OVER.into()));
    assert_eq!(read(&folder.join("a.rs")), "one");
    assert_eq!(move_file(&folder, "a.rs", "A.rs"), Ok(()));
    assert_eq!(move_file(&folder, "A.rs", "deep/a.rs"), Ok(()));
    assert_eq!(read(&folder.join("deep").join("a.rs")), "one");
    assert_eq!(move_file(&folder, "gone.rs", "here.rs"), Err(NOTHING.into()));
}

#[test]
fn a_folder_never_goes_into_itself() {
    let folder = made_up("itself");
    make_file(&folder, "src/cart.rs").expect("it can be made");
    assert_eq!(move_file(&folder, "src", "src/deep"), Err(INTO_ITSELF.into()));
    // Nothing of the way was made before it was refused.
    assert!(!folder.join("src/deep").exists());
    assert!(folder.join("src/cart.rs").is_file());
    assert_eq!(move_file(&folder, "src", "srcs/deep"), Ok(()));
}

#[test]
fn a_file_that_nobody_may_write_is_not_replaced() {
    let folder = made_up("read only");
    std::fs::write(folder.join("a.rs"), "one\n").expect("it can be written");
    let open = edit(&folder, "a.rs").expect("it can be read");
    let mut rights = folder.join("a.rs").metadata().expect("it is there").permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(folder.join("a.rs"), rights).expect("it can be set");
    assert_eq!(save(&folder, "a.rs", "two\n", open.stamp), Err(CANNOT.into()));
    assert_eq!(read(&folder.join("a.rs")), "one\n");
}

#[cfg(unix)]
#[test]
fn a_link_is_never_renamed_over_the_file_it_points_to_or_leads_into_git() {
    let folder = made_up("links");
    std::fs::write(folder.join("cart.rs"), "the true one\n").expect("it can be written");
    std::os::unix::fs::symlink("cart.rs", folder.join("link.rs")).expect("a link can be made");
    std::os::unix::fs::symlink(".git", folder.join("into")).expect("a link can be made");
    // Both paths lead to the same file, and a rename would put the link over it.
    assert_eq!(move_file(&folder, "link.rs", "cart.rs"), Err(OVER.into()));
    assert_eq!(read(&folder.join("cart.rs")), "the true one\n");
    // Git's own folder under a name of its own.
    for path in ["into/HEAD", "into/hooks/pre-commit"] {
        assert_eq!(place(&folder, path).map(drop), Err(GIT.into()), "{path}");
    }
    assert_eq!(read(&folder.join(".git").join("HEAD")), "made up");
    // A link to a file below the folder is still saved through, and keeps its place.
    let open = edit(&folder, "link.rs").expect("it can be read");
    assert!(save(&folder, "link.rs", "mine\n", open.stamp).is_ok());
    assert!(folder.join("link.rs").symlink_metadata().expect("it is there").is_symlink());
    assert_eq!(read(&folder.join("cart.rs")), "mine\n");
}

#[test]
fn a_saved_file_keeps_its_line_ends_its_bom_and_its_end() {
    let folder = made_up("form");
    let kept = |was: &[u8], change: fn(&str) -> String, want: &[u8]| {
        std::fs::write(folder.join("a.rs"), was).expect("it can be written");
        let open = edit(&folder, "a.rs").expect("it can be read");
        assert!(save(&folder, "a.rs", &change(&open.text), open.stamp).is_ok());
        assert_eq!(read_bytes(&folder.join("a.rs")), want);
    };
    kept(b"one\r\ntwo\r\n", |text| text.replace("two", "three"), b"one\r\nthree\r\n");
    kept(b"\xEF\xBB\xBFone\n", |text| text.into(), b"\xEF\xBB\xBFone\n");
    kept(b"one\ntwo", |text| text.into(), b"one\ntwo");
    // Line ends that are not all the same keep their own, because nothing that the person left alone may change.
    kept(b"one\r\ntwo\n", |text| text.into(), b"one\r\ntwo\n");
}

#[test]
fn a_file_that_changed_meanwhile_is_not_written_over() {
    let folder = made_up("stamp");
    std::fs::write(folder.join("a.rs"), "one\n").expect("it can be written");
    let open = edit(&folder, "a.rs").expect("it can be read");
    std::fs::write(folder.join("a.rs"), "the agent wrote this\n").expect("it can be written");
    assert_eq!(save(&folder, "a.rs", "mine\n", open.stamp), Ok(Saved::Changed));
    assert_eq!(read(&folder.join("a.rs")), "the agent wrote this\n");
    let now = stamp(&folder, "a.rs").expect("it is there");
    assert!(matches!(save(&folder, "a.rs", "mine\n", now), Ok(Saved::Done(_))), "save mine");
    assert_eq!(read(&folder.join("a.rs")), "mine\n");
}

#[test]
fn what_cannot_be_edited_says_why() {
    let folder = made_up("limits");
    std::fs::write(folder.join("picture.png"), [0x89, b'P', b'N', b'G', 0, 1, 2]).expect("it can be written");
    std::fs::write(folder.join("big.rs"), vec![b'x'; LARGEST_EDIT as usize + 1]).expect("it can be written");
    std::fs::write(folder.join("middling.rs"), vec![b'x'; LARGEST_EDIT_THERE as usize + 1]).expect("it can be written");
    std::fs::write(folder.join("key.pem"), "made up\n").expect("it can be written");
    std::fs::write(folder.join("plain.rs"), "made up\n").expect("it can be written");
    let text = |open: Result<Edit, String>| open.map(|open| open.text);
    assert_eq!(text(edit(&folder, "picture.png")), Err(NOT_TEXT.into()));
    assert_eq!(text(edit(&folder, "big.rs")), Err("A file to edit can have 1 MB at most.".into()));
    // A file of another device travels in one question, so it may be smaller than one here.
    assert!(edit(&folder, "middling.rs").is_ok());
    assert_eq!(text(edit_there(&folder, "middling.rs")), Err("A file to edit can have 256 KB at most.".into()));
    assert_eq!(text(edit(&folder, "gone.rs")), Err(NOTHING.into()));
    // On this device the values are there after the click, and on another one never.
    assert_eq!(text(edit(&folder, "key.pem")), Ok("made up\n".into()));
    assert_eq!(text(edit_there(&folder, "key.pem")), Err(KEYS_THERE.into()));
    assert_eq!(text(edit_there(&folder, "plain.rs")), Ok("made up\n".into()));
}

#[test]
fn a_covered_value_is_never_saved_over_the_true_one() {
    let folder = made_up("covered");
    std::fs::write(folder.join("a.env"), "KEY=made-up-value\n").expect("it can be written");
    let open = edit(&folder, "a.env").expect("it can be read");
    let covered = format!("KEY={COVERED_MARK}value]\n");
    assert_eq!(save(&folder, "a.env", &covered, open.stamp), Err(COVERED.into()));
    assert_eq!(read(&folder.join("a.env")), "KEY=made-up-value\n");
}

#[test]
fn counting_has_what_git_ignores_and_stops_at_ten_thousand() {
    let folder = made_up("count");
    make_file(&folder, "docs/a.md").expect("it can be made");
    make_file(&folder, "docs/deep/b.md").expect("it can be made");
    make_folder(&folder, "docs/empty").expect("it can be made");
    std::fs::write(folder.join("docs/.env"), "made up").expect("it can be written");
    assert_eq!(count(&folder, "docs"), Ok(Counted { files: 3, more: false }));
    assert_eq!(count(&folder, "docs/empty"), Ok(Counted { files: 0, more: false }));
    // Never its own folder, whose files are no work of anybody.
    assert_eq!(count(&folder, "."), Err(OUTSIDE.into()));
    for nr in 0..=MOST_COUNTED {
        make_file(&folder, &format!("many/{nr}.rs")).expect("it can be made");
    }
    assert_eq!(count(&folder, "many"), Ok(Counted { files: MOST_COUNTED, more: true }));
}

#[test]
fn a_save_leaves_no_file_beside_the_one_it_wrote() {
    let folder = made_up("whole");
    std::fs::write(folder.join("a.rs"), "one\n").expect("it can be written");
    let open = edit(&folder, "a.rs").expect("it can be read");
    save(&folder, "a.rs", "two\n", open.stamp).expect("it can be saved");
    let left: Vec<String> = std::fs::read_dir(&folder)
        .expect("it is there")
        .filter_map(|at| Some(at.ok()?.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.contains("agentmind-"))
        .collect();
    assert_eq!(left, Vec::<String>::new());
}

#[test]
fn a_copy_takes_the_first_free_name_and_never_goes_over_anything() {
    let folder = made_up("copy");
    std::fs::write(folder.join("a.tar.gz"), "one").expect("it can be written");
    std::fs::write(folder.join(".env"), "KEY=made-up").expect("it can be written");
    make_folder(&folder, "docs").expect("it can be made");
    let copy = |from: &str, into: &str| copy_file(&folder, from, into);
    assert_eq!(copy("a.tar.gz", "docs").as_deref(), Ok("docs/a.tar.gz"), "the same name where it is free");
    assert_eq!(copy("a.tar.gz", "").as_deref(), Ok("a.tar copy.gz"));
    assert_eq!(copy("a.tar.gz", "").as_deref(), Ok("a.tar copy 2.gz"));
    assert_eq!(copy("a.tar copy.gz", "").as_deref(), Ok("a.tar copy 3.gz"), "a copy of a copy counts on");
    assert_eq!(copy(".env", "").as_deref(), Ok(".env copy"));
    assert_eq!(read(&folder.join("a.tar copy 3.gz")), "one");
    assert_eq!(read(&folder.join("docs/a.tar.gz")), "one");
    assert_eq!(copy("gone.rs", ""), Err(NOTHING.into()));
    assert_eq!(copy("a.tar.gz", "gone"), Err(NOTHING.into()));
    for not in ["../other", "/etc", ".git", ".GIT"] {
        assert!(copy("a.tar.gz", not).is_err() && copy(not, "docs").is_err(), "{not}");
    }
}

#[test]
fn a_folder_is_copied_whole_or_not_at_all() {
    let folder = made_up("copy-folder");
    make_file(&folder, "src/ui/a.rs").expect("it can be made");
    make_folder(&folder, "src/v1.2").expect("it can be made");
    let copy = |from: &str, into: &str| copy_file(&folder, from, into);
    assert_eq!(copy("src", "").as_deref(), Ok("src copy"));
    assert!(folder.join("src copy/ui/a.rs").is_file() && folder.join("src copy/v1.2").is_dir());
    assert_eq!(copy("src/v1.2", "src").as_deref(), Ok("src/v1.2 copy"), "a folder has no ending");
    assert_eq!(copy("src", "src/ui"), Err(INTO_ITSELF.into()));
    assert_eq!(copy("src", "src"), Err(INTO_ITSELF.into()));
    // A repository in it, and then more than goes.
    std::fs::create_dir_all(folder.join("src/sub/.git")).expect("it can be made");
    assert_eq!(copy("src", ""), Err(GIT_IN_IT.into()));
    for nr in 0..=MOST_COPIED {
        make_file(&folder, &format!("many/{nr}.rs")).expect("it can be made");
    }
    assert_eq!(copy("many", ""), Err(TOO_MUCH.into()));
    let large = std::fs::File::create(folder.join("large.bin")).expect("it can be made");
    large.set_len(LARGEST_COPY + 1).expect("only its length is that large");
    assert_eq!(copy("large.bin", ""), Err(TOO_MUCH.into()));
    let mut left: Vec<String> = std::fs::read_dir(&folder)
        .expect("it is there")
        .filter_map(|at| Some(at.ok()?.file_name().to_string_lossy().into_owned()))
        .collect();
    left.sort_unstable();
    assert_eq!(left, [".git", "large.bin", "many", "src", "src copy"], "nothing of a copy that failed is left");
    let _ = std::fs::remove_dir_all(folder);
}

#[cfg(unix)]
#[test]
fn a_link_is_copied_only_where_it_stays_below_the_folder() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let folder = made_up("copy-links");
    let other = folder.parent().expect("it has one").join("other.rs");
    std::fs::write(&other, "not for a copy").expect("it can be written");
    make_file(&folder, "src/cart.rs").expect("it can be made");
    std::fs::write(folder.join("src/cart.rs"), "mine").expect("it can be written");
    std::fs::set_permissions(folder.join("src"), std::fs::Permissions::from_mode(0o700)).expect("it can be set");
    symlink("cart.rs", folder.join("src/link.rs")).expect("a link can be made");
    let copy = |from: &str, into: &str| copy_file(&folder, from, into);
    assert_eq!(copy("src", "").as_deref(), Ok("src copy"));
    let link = folder.join("src copy/link.rs");
    assert!(link.is_symlink() && link.canonicalize().expect("it leads there").ends_with("src copy/cart.rs"));
    let rights = folder.join("src copy").metadata().expect("it is there").permissions().mode();
    assert_eq!(rights & 0o777, 0o700, "nobody reads more in the copy");
    // A link that the person copies alone gives the file it leads to.
    assert_eq!(copy("src/link.rs", "").as_deref(), Ok("link.rs"));
    assert!(!folder.join("link.rs").is_symlink() && read(&folder.join("link.rs")) == "mine");
    for leads in ["../../other.rs", "../.git/HEAD", "gone.rs"] {
        let _ = std::fs::remove_file(folder.join("src/out.rs"));
        symlink(leads, folder.join("src/out.rs")).expect("a link can be made");
        assert_eq!(copy("src", ""), Err(LINK_OUT.into()), "{leads}");
    }
    assert!(copy("src/out.rs", "").is_err() && !folder.join("src copy 2").exists());
}
