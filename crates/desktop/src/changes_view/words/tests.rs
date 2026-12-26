use super::*;

fn row(path: &str, kind: Kind) -> Row {
    Row::new(FileChange { path: path.into(), old_path: None, kind, added: 2, removed: 0, binary: false })
}

#[test]
fn a_path_is_split_so_its_name_stays_visible() {
    let parts = |path| (row(path, Kind::Added).folder, row(path, Kind::Added).name);
    assert_eq!(parts("src/ui/list.rs"), ("src/ui".into(), "list.rs".into()));
    assert_eq!(parts("list.rs"), ("".into(), "list.rs".into()));
    assert_eq!(parts("vendor/other/"), ("vendor".into(), "other/".into()));
    assert_eq!(parts("a/\u{1b}[2Jb\u{202e}.rs"), ("a".into(), "␛[2Jb<U+202E>.rs".into()));
}

#[test]
fn a_name_that_is_cut_keeps_its_ending() {
    let ending = |name| {
        let row = row(name, Kind::Added);
        row.name[row.ending()..].to_string()
    };
    let found =
        ["card.test.ts", "cart.rs", ".env", "Makefile", "a.very-long-word-that-is-no-ending.rs", "notes."].map(ending);
    assert_eq!(found, [".test.ts", ".rs", "", "", ".rs", "."]);
}

#[test]
fn notes_about_the_file_are_not_those_about_its_lines() {
    let notes = "\\ File mode changed.\n\\ Now a link.\n";
    assert_eq!(about_file(&format!("--- a/x\n+++ b/x\n{notes}")), Some("File mode changed. Now a link.".into()));
    assert_eq!(about_file("--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\n"), None);
}

#[test]
fn long_and_generated_files_are_closed_at_first() {
    let row = |path: &str, added| {
        let mut row = row(path, Kind::Modified);
        row.file.added = added;
        row
    };
    let rows = [("src/a.rs", 5), ("web/yarn.lock", 5), ("src/api.generated.ts", 5), ("src/big.rs", 2_001)]
        .map(|(path, n)| row(path, n));
    assert_eq!(closed(&rows), [None, Some("Generated"), Some("Generated"), Some("Large")]);
    let many: Vec<_> = (0..12).map(|n| row(&format!("{n}.rs"), 1_900)).collect();
    assert_eq!(closed(&many).iter().filter(|c| c.is_none()).count(), 10);
    assert_eq!(closed(&many)[11], Some(""));
}

#[test]
fn changed_lines_next_to_each_other_are_one_change() {
    let diff = "--- a/x\n+++ b/x\n@@ -1,3 +1,4 @@\n a\n-b\n\\ No newline at end of file\n+c\n+d\n e\n@@ -9 +10,2 @@ f\n g\n+h\n";
    let group = |old, new, removed, added| Group { old, new, removed, added };
    assert_eq!(groups(diff), [group(2, 2, 1, 2), group(10, 11, 0, 1)]);
    let changed: Vec<_> = changed(diff).into_iter().map(|c| (c.added, c.old, c.new, &diff[c.text])).collect();
    assert_eq!(changed, [(false, 2, 2, "b"), (true, 3, 2, "c"), (true, 3, 3, "d"), (true, 10, 11, "h")]);
}

#[test]
fn a_session_that_edited_or_committed_is_never_said_to_have_changed_nothing() {
    let says = |edited, committed| no_files(&Compare::Session, Did { edited, committed }).1;
    assert!(says(false, false).contains("has not changed any files"));
    for (edited, committed) in [(true, false), (false, true), (true, true)] {
        assert!(!says(edited, committed).contains("has not changed"));
        assert_eq!(says(edited, committed).contains("commits"), committed);
    }
}

#[test]
fn a_row_reads_as_a_sentence() {
    assert_eq!(row("src/a.rs", Kind::Added).label(), "src/a.rs, added, 2 added");
    let mut renamed = row("b.rs", Kind::Renamed).file;
    (renamed.old_path, renamed.removed) = (Some("a.rs".into()), 1);
    assert_eq!(Row::new(renamed).label(), "b.rs, renamed from a.rs, 2 added, 1 removed");
}

#[test]
fn the_top_line_is_followed_when_lines_above_it_change() {
    let lines = [(1, "}"), (8, "fn b() {"), (9, "}"), (30, "fn b() {")];
    assert_eq!(same_line(5, "fn b() {", lines.into_iter()), Some(8));
    assert_eq!(same_line(10, "gone", lines.into_iter()), Some(9));
    assert_eq!(same_line(10, "gone", [].into_iter()), None);
}

#[test]
fn an_edited_file_finds_its_row_however_its_path_is_written() {
    let rows = ["cart.rs", "src/cart.rs", "tests/cart.rs", "src/smart.rs"].map(|path| row(path, Kind::Modified));
    let found = ["src/cart.rs", "/work/shop/tests/cart.rs", "src\\cart.rs", "cart.rs", "art.rs", "README.md"]
        .map(|path| row_of(rows.iter(), path));
    assert_eq!(found, [Some(1), Some(2), Some(1), Some(0), None, None]);
}
