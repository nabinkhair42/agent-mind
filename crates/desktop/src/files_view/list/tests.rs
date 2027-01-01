use super::*;
use crate::files_view::edit::tests::{drawn, folder, page_in_a_window};
// The kit has a `test` of its own.
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use std::path::Path;

/// The page on made-up files, which are also in its tree.
fn with_files<'a>(
    root: &Path,
    paths: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<FilesView>, &'a mut VisualTestContext) {
    write(root, paths);
    let (files, cx) = page_in_a_window(root, cx);
    files.update_in(cx, |files, window, cx| files.refresh(window, cx));
    drawn(cx);
    (files, cx)
}

fn write(root: &Path, paths: &[&str]) {
    for path in paths {
        let file = root.join("shop").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "made up\n").unwrap();
    }
}

fn chosen(files: &Entity<FilesView>, cx: &mut VisualTestContext) -> Option<String> {
    files.read_with(cx, |files, cx| files.chosen(cx).map(|(_, path, _)| path))
}

fn rows(files: &Entity<FilesView>, cx: &mut VisualTestContext) -> Vec<String> {
    files.read_with(cx, |files, cx| {
        let rows = files.list.0.read(cx).delegate();
        rows.rows.iter().filter_map(|ix| Some(rows.tree.nodes.get(*ix)?.path.clone())).collect()
    })
}

#[gpui_kit::test]
fn a_file_that_opens_from_elsewhere_is_shown_in_the_tree_once_it_is_there(cx: &mut TestAppContext) {
    let root = folder("shown");
    let (files, cx) = with_files(&root, &["src/cart.rs"], cx);
    assert_eq!(rows(&files, cx), ["src", "notes.txt"]);
    // An agent wrote it a moment ago, so the tree does not know it yet.
    write(&root, &["docs/deep/plan.md"]);
    let keyboard = cx.update(|window, cx| window.focused(cx));
    files.update_in(cx, |files, window, cx| files.open("docs/deep/plan.md".into(), None, window, cx));
    drawn(cx);
    files.update_in(cx, |files, window, cx| files.refresh(window, cx));
    drawn(cx);
    assert_eq!(rows(&files, cx), ["docs", "docs/deep", "docs/deep/plan.md", "src", "notes.txt"]);
    assert_eq!(chosen(&files, cx).as_deref(), Some("docs/deep/plan.md"));
    assert!(cx.update(|window, cx| window.focused(cx)) == keyboard, "the keyboard stays where it was");
    // Rows that come above it do not choose another one.
    write(&root, &["a/b.rs"]);
    files.update_in(cx, |files, window, cx| files.refresh(window, cx));
    drawn(cx);
    assert_eq!(rows(&files, cx)[0], "a");
    assert_eq!(chosen(&files, cx).as_deref(), Some("docs/deep/plan.md"));
    let selected = files.read_with(cx, |files, cx| files.list.0.read(cx).selected_index());
    assert_eq!(selected, Some(IndexPath::new(3)), "the arrows go on from there");
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn what_is_new_goes_where_the_chosen_row_is(cx: &mut TestAppContext) {
    let root = folder("new-at");
    let (files, cx) = with_files(&root, &["src/cart.rs", "docs/plan.md"], cx);
    let make = |button: &str, name: &str, cx: &mut VisualTestContext| {
        files.update_in(cx, |files, window, cx| files.browse(window, cx));
        drawn(cx);
        cx.update(|window, cx| window.click(SharedString::from(button.to_string()), cx));
        drawn(cx);
        cx.update(|window, cx| window.input(name, cx));
        cx.update(|window, cx| window.press("enter", cx));
        drawn(cx);
        cx.update(|window, cx| window.press("escape", cx));
        drawn(cx);
    };
    files.update_in(cx, |files, window, cx| files.point_at("src/cart.rs", window, cx));
    make("New file", "deep/money.rs", cx);
    assert!(root.join("shop/src/deep/money.rs").is_file(), "beside the file, with the folder on the way");
    assert_eq!(chosen(&files, cx).as_deref(), Some("src/deep/money.rs"));
    files.update_in(cx, |files, window, cx| files.point_at("docs", window, cx));
    make("New folder", "a/b", cx);
    assert!(root.join("shop/docs/a/b").is_dir(), "in the folder");
    assert!(rows(&files, cx).contains(&"docs/a/b".into()), "it stays in the tree without a file");
    assert_eq!(chosen(&files, cx).as_deref(), Some("src/deep/money.rs"), "after Escape the open file is chosen");
    files.update_in(cx, |files, window, cx| files.browse(window, cx));
    drawn(cx);
    cx.update(|window, cx| window.click("collapse-all", cx));
    drawn(cx);
    assert_eq!(rows(&files, cx), ["docs", "src", "notes.txt"]);
    make("New file", "top.txt", cx);
    assert!(root.join("shop/top.txt").is_file(), "without a row the top folder");
    // Where files are filtered the field stands above them, and the buttons have gone.
    files.update_in(cx, |files, window, cx| {
        files.browse(window, cx);
        files.list.0.update(cx, |list, cx| list.set_query("cart", window, cx));
    });
    drawn(cx);
    cx.update(|window, _| assert!(window.try_find("collapse-all").is_none()));
    files.update_in(cx, |files, window, cx| {
        files.begin(What::New { within: "src".into(), folder: false }, window, cx);
    });
    drawn(cx);
    cx.update(|window, _| assert!(window.try_find("name-row").is_some()));
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}
