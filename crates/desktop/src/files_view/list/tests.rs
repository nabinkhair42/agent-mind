use super::*;
use crate::files_view::edit::tests::{drawn, folder, page_in_a_window};
// The kit has a `test` of its own.
use core::prelude::v1::test;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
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

fn place_of(path: &str, files: &Entity<FilesView>, cx: &mut VisualTestContext) -> Point<Pixels> {
    let row = files.read_with(cx, |files, cx| files.list.0.read(cx).delegate().place(path)).unwrap().row;
    cx.update(|window, _| window.find(format!("list-item-{}", IndexPath::new(row))).bounds().center())
}

/// Takes the row in the hand and holds it there.
fn drag(from: Point<Pixels>, to: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(from + point(px(5.), px(1.)), Some(MouseButton::Left), cx);
        window.pointer_move(to, Some(MouseButton::Left), cx);
    });
}

#[gpui_kit::test]
fn a_row_is_dragged_into_a_folder_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let root = folder("drag");
    let (files, cx) = with_files(&root, &["src/ui/a.rs", "src/cart.rs", "docs/only.md"], cx);
    files.update_in(cx, |files, window, cx| files.edit_path("notes.txt".into(), window, cx));
    drawn(cx);
    cx.update(|window, cx| window.input("mine ", cx));
    files.update_in(cx, |files, window, cx| files.browse(window, cx));
    drawn(cx);
    let (from, to) = (place_of("notes.txt", &files, cx), place_of("src", &files, cx));
    drag(from, to, cx);
    let over = |cx: &mut VisualTestContext| files.read_with(cx, |f, cx| f.list.0.read(cx).delegate().over.clone());
    assert_eq!(over(cx).as_deref(), Some("src"), "the folder under the pointer is marked");
    assert!(!rows(&files, cx).contains(&"src/ui".into()));
    drawn(cx);
    assert!(rows(&files, cx).contains(&"src/ui".into()), "a closed one opens after a moment");
    // Onto a file is into its folder.
    let to = place_of("src/cart.rs", &files, cx);
    cx.update(|window, cx| {
        window.pointer_move(to, Some(MouseButton::Left), cx);
        window.pointer_up(to, MouseButton::Left, cx);
    });
    drawn(cx);
    let shop = root.join("shop");
    assert!(shop.join("src/notes.txt").is_file() && !shop.join("notes.txt").exists());
    assert_eq!((over(cx), chosen(&files, cx).as_deref()), (None, Some("src/notes.txt")));
    files.read_with(cx, |files, cx| {
        assert!(files.in_place(), "the tree stays in sight");
        let editing = files.editor(cx).expect("it is still being changed").read(cx);
        assert!(editing.path == "src/notes.txt" && editing.changed, "what was typed follows");
    });
    // The last file of a folder leaves the folder in the tree, and a folder does not go into itself.
    let to = place_of("src/ui", &files, cx);
    drag(place_of("src", &files, cx), to, cx);
    assert_eq!(over(cx), None);
    cx.update(|window, cx| window.pointer_up(to, MouseButton::Left, cx));
    files.update_in(cx, |files, window, cx| files.carry("docs/only.md".into(), "only.md".into(), window, cx));
    drawn(cx);
    assert!(shop.join("src/ui/a.rs").is_file() && rows(&files, cx).contains(&"docs".into()));
    // Never over something that is there.
    write(&root, &["src/only.md"]);
    files.update_in(cx, |files, window, cx| files.carry("only.md".into(), "src/only.md".into(), window, cx));
    drawn(cx);
    assert!(shop.join("only.md").is_file());
    // "Undo" of the note.
    std::fs::remove_file(shop.join("src/only.md")).unwrap();
    files.update_in(cx, |files, window, cx| files.carry("only.md".into(), "src/only.md".into(), window, cx));
    drawn(cx);
    cx.update(|window, cx| window.click("act", cx));
    drawn(cx);
    assert!(shop.join("only.md").is_file() && !shop.join("src/only.md").exists());
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

/// With the keys of the app.
fn with_keys(cx: &mut VisualTestContext) {
    cx.update(|_, cx| crate::ui::bind_keys(Default::default(), cx));
}

#[gpui_kit::test]
fn the_keys_cut_copy_and_paste_the_chosen_row(cx: &mut TestAppContext) {
    let root = folder("paste");
    let (files, cx) = with_files(&root, &["src/cart.rs", "docs/plan.md"], cx);
    with_keys(cx);
    let shop = root.join("shop");
    let at = |path: &str, keys: &str, cx: &mut VisualTestContext| {
        files.update_in(cx, |files, window, cx| {
            files.browse(window, cx);
            files.point_at(path, window, cx);
        });
        drawn(cx);
        cx.update(|window, cx| window.press(keys, cx));
        drawn(cx);
    };
    let (cut, copy, paste) =
        if cfg!(target_os = "macos") { ("cmd-x", "cmd-c", "cmd-v") } else { ("ctrl-x", "ctrl-c", "ctrl-v") };
    at("src/cart.rs", copy, cx);
    let text = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(text, Some(shop.join("src/cart.rs").to_string_lossy().into_owned()), "as Copy path");
    at("docs", paste, cx);
    assert!(shop.join("docs/cart.rs").is_file());
    assert_eq!(chosen(&files, cx).as_deref(), Some("docs/cart.rs"));
    at("docs/plan.md", paste, cx);
    assert!(shop.join("docs/cart copy.rs").is_file(), "beside a file, under a free name");
    // A folder on itself goes beside itself.
    at("docs", copy, cx);
    at("docs", paste, cx);
    assert!(shop.join("docs copy/plan.md").is_file());

    let is_cut = |cx: &mut VisualTestContext| files.read_with(cx, |f, cx| f.list.0.read(cx).delegate().cut.clone());
    at("src/cart.rs", cut, cx);
    assert_eq!(is_cut(cx).as_deref(), Some("src/cart.rs"));
    assert!(shop.join("src/cart.rs").is_file(), "nothing moves before Paste");
    cx.update(|window, cx| window.press("escape", cx));
    assert!(is_cut(cx).is_none() && files.read_with(cx, |files, _| files.in_place() && files.taken.is_none()));
    at("docs copy/plan.md", cut, cx);
    at("src", paste, cx);
    assert!(shop.join("src/plan.md").is_file() && !shop.join("docs copy/plan.md").exists() && is_cut(cx).is_none());

    // What came into the clipboard since belongs to the field of the filter.
    at("src/cart.rs", copy, cx);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("plan".into())));
    at("docs", paste, cx);
    assert!(files.read_with(cx, |files, cx| files.list.0.read(cx).delegate().filtered()));
    assert!(!shop.join("docs/cart copy 2.rs").exists());
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn the_keys_for_the_trash_mean_the_chosen_row_while_nothing_is_typed(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let root = folder("trash-key");
    let (files, cx) = with_files(&root, &["src/cart.rs"], cx);
    with_keys(cx);
    let backspace = if cfg!(target_os = "macos") { "cmd-backspace" } else { "ctrl-backspace" };
    for (nr, key) in ["delete", backspace].into_iter().enumerate() {
        files.update_in(cx, |files, window, cx| {
            files.browse(window, cx);
            files.point_at("src/cart.rs", window, cx);
            // So that the key only says why, because a test never calls the trash of the system.
            files.cannot_write = Some("made up".into());
        });
        drawn(cx);
        let toasts = |cx: &mut VisualTestContext| cx.update(|window, cx| window.notifications(cx).len());
        assert_eq!(toasts(cx), 0, "{nr}");
        cx.update(|window, cx| window.press(key, cx));
        cx.run_until_parked();
        assert_eq!(toasts(cx), 1, "{key}");
        cx.update(|window, cx| Toast::close(&"files".into(), window, cx));
        drawn(cx);
    }
    // Who empties the filter with these keys and presses once more loses nothing.
    files.update_in(cx, |files, window, cx| files.open("src/cart.rs".into(), None, window, cx));
    drawn(cx);
    files.update_in(cx, |files, window, cx| files.browse(window, cx));
    drawn(cx);
    cx.update(|window, cx| window.input("x", cx));
    drawn(cx);
    for _ in 0..3 {
        cx.update(|window, cx| window.press(backspace, cx));
        drawn(cx);
    }
    assert!(!files.read_with(cx, |files, cx| files.list.0.read(cx).delegate().filtered()));
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 0);
    assert!(root.join("shop/src/cart.rs").is_file());
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

fn row_id(path: &str, files: &Entity<FilesView>, cx: &mut VisualTestContext) -> SharedString {
    let row = files.read_with(cx, |files, cx| files.list.0.read(cx).delegate().place(path)).unwrap().row;
    format!("list-item-{}", IndexPath::new(row)).into()
}

#[gpui_kit::test]
fn after_a_click_the_keys_mean_the_row_and_after_a_double_click_the_text(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let root = folder("click-keys");
    let (files, cx) = with_files(&root, &["plan.md", "cart.rs"], cx);
    with_keys(cx);
    files.update_in(cx, |files, _, cx| {
        files.width = px(900.); // It is measured with the next frame, which never comes in a test.
        cx.notify();
    });
    drawn(cx);
    let id = row_id("plan.md", &files, cx);
    cx.update(|window, cx| window.click(id, cx));
    drawn(cx);
    let shown = files.read_with(cx, |files, _| files.wanted.as_ref().map(|(path, _)| path.clone()));
    assert_eq!(shown.as_deref(), Some("plan.md"), "one click shows the file");
    cx.update(|window, cx| window.press("f2", cx));
    drawn(cx);
    let renaming = |cx: &mut VisualTestContext| {
        files.read_with(cx, |files, cx| {
            files.list.0.read(cx).delegate().naming.as_ref().map(|naming| naming.what.clone())
        })
    };
    assert!(matches!(renaming(cx), Some(What::Rename { path }) if path == "plan.md"), "F2 renames the clicked file");
    cx.update(|window, cx| window.press("escape", cx));
    drawn(cx);
    // So that the key only says why, because a test never calls the trash of the system.
    files.update(cx, |files, _| files.cannot_write = Some("made up".into()));
    let toasts = |cx: &mut VisualTestContext| cx.update(|window, cx| window.notifications(cx).len());
    cx.update(|window, cx| window.press("delete", cx));
    cx.run_until_parked();
    assert_eq!(toasts(cx), 1, "Delete means the clicked file");
    cx.update(|window, cx| Toast::close(&"files".into(), window, cx));
    drawn(cx);
    // After a double click the keys mean the text.
    let id = row_id("cart.rs", &files, cx);
    cx.update(|window, cx| window.double_click(id, cx));
    drawn(cx);
    cx.update(|window, cx| window.press("delete", cx));
    cx.update(|window, cx| window.press("f2", cx));
    cx.run_until_parked();
    assert!(toasts(cx) == 0 && renaming(cx).is_none(), "the keys in the file never take it");
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}
