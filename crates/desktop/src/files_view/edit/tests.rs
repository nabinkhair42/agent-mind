use super::*;
use crate::ui::Shared;
use crate::ui::links::Rich;
use crate::ui::transcript::Transcript;
// The kit has a `test` of its own.
use core::prelude::v1::test;
use std::path::PathBuf;
use std::time::Duration;

fn folder(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("agentmind-edit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("shop")).unwrap();
    std::fs::write(root.join("shop/notes.txt"), "one\ntwo\n").unwrap();
    root
}

struct Page;

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// With the made-up session `session:a`, which works in `shop`.
fn made_up(root: &std::path::Path, cx: &mut TestAppContext) -> Shared {
    let shared = Shared::made_up(root.join("data"), cx);
    let store = agentmind::store::Store::open(&root.join("data/graph.db")).unwrap();
    // As the reader writes a path on Windows: `c:/app`.
    let mut shop = root.join("shop").to_string_lossy().replace('\\', "/");
    shop[..1].make_ascii_lowercase();
    let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/none/a.jsonl', 0, 'a', ?1, '', 0)";
    store.conn.execute(sql, [shop]).unwrap();
    shared
}

fn opened<'a>(root: &std::path::Path, cx: &'a mut TestAppContext) -> (Entity<Editing>, &'a mut VisualTestContext) {
    let shared = made_up(root, cx);
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Page);
    let place = (Root::Here(root.join("shop")), "session:a".to_string(), shared.backend.clone());
    let begun = cx.update(|window, cx| begin(place, "notes.txt".into(), "text".into(), (1, false, false), window, cx));
    cx.run_until_parked();
    let editing = cx.update(|_, cx| find(&Root::Here(root.join("shop")), "notes.txt", cx)).unwrap();
    drop(begun);
    (editing, cx)
}

fn typed(editing: &Entity<Editing>, text: &str, cx: &mut VisualTestContext) {
    let editor = editing.read_with(cx, |editing, _| editing.editor.clone());
    editor.update_in(cx, |editor, window, cx| editor.replace_all(text.to_string(), window, cx));
    cx.run_until_parked();
}

/// The file changes on the disk with another size, as when an agent writes.
fn agent_writes(root: &std::path::Path, text: &str, cx: &mut VisualTestContext) {
    std::fs::write(root.join("shop/notes.txt"), text).unwrap();
    cx.executor().advance_clock(Duration::from_millis(10));
}

fn done(task: Task<bool>, cx: &mut VisualTestContext) -> bool {
    let out = std::rc::Rc::new(std::cell::Cell::new(None));
    let put = out.clone();
    cx.update(|_, cx| cx.spawn(async move |_| put.set(Some(task.await))).detach());
    cx.run_until_parked();
    out.get().unwrap()
}

#[gpui_kit::test]
fn what_is_typed_is_saved_and_then_nothing_waits(cx: &mut TestAppContext) {
    let root = folder("save");
    let (editing, cx) = opened(&root, cx);
    typed(&editing, "one\ntwo\nthree\n", cx);
    assert!(editing.read_with(cx, |editing, _| editing.changed));
    assert_eq!(cx.update(|_, cx| unsaved(cx).len()), 1);
    let saved = editing.update(cx, |editing, cx| editing.save(false, cx));
    cx.run_until_parked();
    assert!(done(saved, cx));
    assert_eq!(std::fs::read_to_string(root.join("shop/notes.txt")).unwrap(), "one\ntwo\nthree\n");
    assert!(cx.update(|_, cx| unsaved(cx).is_empty()));
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn a_change_of_the_agent_comes_in_when_nothing_was_typed(cx: &mut TestAppContext) {
    let root = folder("take");
    let (editing, cx) = opened(&root, cx);
    agent_writes(&root, "one\ntwo\nfrom the agent\n", cx);
    editing.update_in(cx, |editing, window, cx| editing.look(window, cx));
    cx.run_until_parked();
    editing.read_with(cx, |editing, cx| {
        assert_eq!(editing.editor.read(cx).value().as_ref(), "one\ntwo\nfrom the agent\n");
        assert!(!editing.changed && editing.theirs.is_none());
    });
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn own_changes_are_never_written_over_a_change_of_the_agent_without_a_click(cx: &mut TestAppContext) {
    let root = folder("theirs");
    let (editing, cx) = opened(&root, cx);
    typed(&editing, "mine\n", cx);
    agent_writes(&root, "one\ntwo\nfrom the agent\n", cx);
    let saved = editing.update(cx, |editing, cx| editing.save(false, cx));
    cx.run_until_parked();
    assert!(!done(saved, cx));
    assert_eq!(std::fs::read_to_string(root.join("shop/notes.txt")).unwrap(), "one\ntwo\nfrom the agent\n");
    assert!(editing.read_with(cx, |editing, _| editing.theirs.is_some() && editing.changed));
    // "Save mine".
    let saved = editing.update(cx, |editing, cx| editing.save(true, cx));
    cx.run_until_parked();
    assert!(done(saved, cx));
    assert_eq!(std::fs::read_to_string(root.join("shop/notes.txt")).unwrap(), "mine\n");
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn its_version_comes_into_the_editor(cx: &mut TestAppContext) {
    let root = folder("show");
    let (editing, cx) = opened(&root, cx);
    typed(&editing, "mine\n", cx);
    agent_writes(&root, "from the agent\n", cx);
    editing.update_in(cx, |editing, window, cx| editing.look(window, cx));
    cx.run_until_parked();
    editing.update_in(cx, |editing, window, cx| editing.show_theirs(window, cx));
    cx.run_until_parked();
    editing.read_with(cx, |editing, cx| {
        assert_eq!(editing.editor.read(cx).value().as_ref(), "from the agent\n");
        assert!(!editing.changed && editing.theirs.is_none());
    });
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn the_page_finds_the_changes_again_after_another_session(cx: &mut TestAppContext) {
    let root = folder("page");
    let shared = made_up(&root, cx);
    let backend = shared.backend.clone();
    cx.update(gpui_kit::init);
    let (files, cx) = cx.add_window_view(|window, cx| {
        let rich = Rich::new(cx);
        let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
        FilesView::new(shared, talk, window, cx)
    });
    let shop = Root::Here(root.join("shop"));
    let place = (shop.clone(), "session:a".to_string(), backend);
    let begun = cx.update(|window, cx| begin(place, "notes.txt".into(), "text".into(), (1, false, false), window, cx));
    cx.run_until_parked();
    drop(begun);
    files.update_in(cx, |files, window, cx| {
        files.show(Some(shop.clone()), "session:a", window, cx);
        files.open("notes.txt".into(), None, window, cx);
        assert!(files.editor(cx).is_some());
        files.show(Some(Root::Here(root.join("data"))), "session:b", window, cx);
        assert!(files.editing.is_none());
        files.show(Some(shop.clone()), "session:a", window, cx);
        files.open("notes.txt".into(), None, window, cx);
        assert!(files.editor(cx).is_some());
    });
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn a_file_with_keys_is_changed_only_with_its_values(cx: &mut TestAppContext) {
    let root = folder("keys");
    std::fs::write(root.join("shop/.env"), "PORT=3000\n").unwrap();
    let shared = made_up(&root, cx);
    cx.update(gpui_kit::init);
    let (files, cx) = cx.add_window_view(|window, cx| {
        let rich = Rich::new(cx);
        let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
        FilesView::new(shared, talk, window, cx)
    });
    let read = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.update(|_, _| ());
        }
        files.read_with(cx, |files, _| files.refusal())
    };
    files.update_in(cx, |files, window, cx| {
        files.width = px(900.); // It is measured with the next frame, which never comes in a test.
        files.show(Some(Root::Here(root.join("shop"))), "session:a", window, cx);
        files.open(".env".into(), None, window, cx);
    });
    assert!(read(cx).is_some_and(|why| why.starts_with("Show the values to edit")));
    files.update_in(cx, |files, window, cx| files.uncover(true, window, cx));
    assert_eq!(read(cx), None);
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn the_keys_are_bound_as_at_the_start(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::changes_view::bind_keys(cx);
        bind_keys(cx);
        let save = crate::ui::parts::keys(&SaveFile, cx).unwrap();
        assert_eq!((save.key.as_str(), save.modifiers.secondary(cx)), ("s", true));
        assert!(crate::ui::parts::keys(&EditFile, cx).is_some());
    });
}

#[gpui_kit::test]
fn the_editor_puts_numbers_and_text_where_the_reading_view_has_them(cx: &mut TestAppContext) {
    let root = folder("place");
    let shared = made_up(&root, cx);
    cx.update(gpui_kit::init);
    let (files, cx) = cx.add_window_view(|window, cx| {
        let rich = Rich::new(cx);
        let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
        FilesView::new(shared, talk, window, cx)
    });
    let shown = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.update(|_, _| ());
        }
    };
    files.update_in(cx, |files, window, cx| {
        files.width = px(600.); // It is measured with the next frame, which never comes in a test.
        files.show(Some(Root::Here(root.join("shop"))), "session:a", window, cx);
        files.open("notes.txt".into(), None, window, cx);
    });
    shown(cx);
    files.update_in(cx, |files, window, cx| files.begin_edit(window, cx));
    shown(cx);
    let (origin, row, wanted) = files.update_in(cx, |files, window, cx| {
        let editor = files.editor(cx).unwrap().read(cx).editor.read(cx);
        let origin = editor.input_bounds().left() + editor.text_origin_offset().unwrap();
        let (size, rem) = (cx.theme().mono_font_size, window.rem_size());
        // One digit, for a file of two lines.
        (origin, editor.line_height(), (size * 0.7 + rem + EDGE, size * ROWS))
    });
    assert!((origin - wanted.0).abs() < px(0.5), "{origin:?} against {:?}", wanted.0);
    // The window rounds a row to whole pixels. The app's 12.5 make 20 exactly, and the kit's theme in a test 20.8.
    assert!(row.is_some_and(|row| (row - wanted.1).abs() < px(0.5)), "{row:?}");
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}
