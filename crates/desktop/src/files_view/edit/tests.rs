use super::*;
use crate::files_view::name::What;
use crate::ui::Shared;
use crate::ui::links::Rich;
use crate::ui::transcript::Transcript;
// The kit has a `test` of its own.
use core::prelude::v1::test;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;
use std::path::PathBuf;
use std::time::Duration;

pub(in crate::files_view) fn folder(name: &str) -> PathBuf {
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
    let (files, cx) = page_in_a_window(&root, cx);
    for lines in [3, 40, 1200] {
        let text: String = (1..=lines).map(|n| format!("line {n}\n")).collect();
        std::fs::write(root.join("shop/notes.txt"), text).unwrap();
        files.update_in(cx, |files, window, cx| files.open("notes.txt".into(), None, window, cx));
        drawn(cx);
        // The number ends inside the padding of its cell, `px_1` of the kit.
        let (number, text) = cx.update(|window, _| {
            let sources = window.find_all("source");
            let first =
                sources.iter().map(|one| one.bounds()).min_by(|a, b| f32::from(a.top()).total_cmp(&f32::from(b.top())));
            (window.find(("line", 0usize)).bounds().right() - px(4.), first.unwrap().left())
        });
        files.update_in(cx, |files, window, cx| files.begin_edit(window, cx));
        drawn(cx);
        let (at, row) = files.read_with(cx, |files, cx| {
            let editor = files.editor(cx).unwrap().read(cx).editor.read(cx);
            (editor.input_bounds().left() + editor.text_origin_offset().unwrap(), editor.line_height())
        });
        assert!((at - text).abs() < px(0.5), "{lines} lines: text at {at:?}, reading at {text:?}");
        assert!(
            (at - EDGE * 2. - number).abs() < px(0.5),
            "{lines} lines: number at {:?}, reading at {number:?}",
            at - EDGE * 2.
        );
        let size = cx.update(|_, cx| cx.theme().mono_font_size);
        // The window rounds a row to whole pixels. The app's 12.5 make 20 exactly, and the kit's theme in a test 20.8.
        assert!(row.is_some_and(|row| (row - size * ROWS).abs() < px(0.5)), "{row:?}");
        files.update_in(cx, |files, window, cx| files.stop_edit(window, cx));
        drawn(cx);
    }
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

/// With the dialog layer of the kit, which the questions of the app need.
fn asked_in_a_window<'a>(
    root: &std::path::Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Editing>, &'a mut VisualTestContext) {
    let shared = made_up(root, cx);
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Page);
        gpui_kit::component::Root::new(page, window, cx)
    });
    let place = (Root::Here(root.join("shop")), "session:a".to_string(), shared.backend.clone());
    let begun = cx.update(|window, cx| begin(place, "notes.txt".into(), "text".into(), (1, false, false), window, cx));
    cx.run_until_parked();
    drop(begun);
    let editing = cx.update(|_, cx| find(&Root::Here(root.join("shop")), "notes.txt", cx)).unwrap();
    typed(&editing, "mine\n", cx);
    (editing, cx)
}

fn press_button(id: &str, cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.update(|window, cx| window.press("tab", cx));
        cx.run_until_parked();
        let on = cx.update(|window, _| {
            window
                .find_all(SharedString::from(id.to_string()))
                .iter()
                .any(|found| found.try_focused() == Ok(Some(true)))
        });
        if on {
            cx.update(|window, cx| window.press("enter", cx));
            return cx.run_until_parked();
        }
    }
    panic!("Tab never comes to {id}");
}

fn ask_now(done: &std::rc::Rc<std::cell::Cell<bool>>, cx: &mut VisualTestContext) {
    let done = done.clone();
    cx.update(|window, cx| ask(unsaved(cx), window, cx, move |_, _| done.set(true)));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn dont_save_lets_the_text_go(cx: &mut TestAppContext) {
    let root = folder("ask");
    let (_, cx) = asked_in_a_window(&root, cx);
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    ask_now(&done, cx);
    press_button("also", cx);
    assert!(done.get() && cx.update(|_, cx| unsaved(cx).is_empty()));
    assert_eq!(std::fs::read_to_string(root.join("shop/notes.txt")).unwrap(), "one\ntwo\n");
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn save_writes_the_text_before_leaving(cx: &mut TestAppContext) {
    let root = folder("ask-save");
    let (_, cx) = asked_in_a_window(&root, cx);
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    ask_now(&done, cx);
    press_button("yes", cx);
    assert!(done.get() && cx.update(|_, cx| unsaved(cx).is_empty()));
    assert_eq!(std::fs::read_to_string(root.join("shop/notes.txt")).unwrap(), "mine\n");
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn what_was_typed_follows_a_rename_of_the_file_or_of_a_folder_above_it(cx: &mut TestAppContext) {
    let root = folder("renamed");
    let (editing, cx) = opened(&root, cx);
    let shop = Root::Here(root.join("shop"));
    cx.update(|_, cx| renamed(&shop, "note", "x", cx));
    assert_eq!(editing.read_with(cx, |editing, _| editing.path.clone()), "notes.txt", "only a whole name");
    cx.update(|_, cx| renamed(&shop, "notes.txt", "docs/notes.txt", cx));
    cx.update(|_, cx| renamed(&shop, "docs", "papers", cx));
    assert!(cx.update(|_, cx| find(&shop, "papers/notes.txt", cx)).is_some_and(|found| found == editing));
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn unsaved_text_is_kept_at_an_end_without_asking_but_never_one_with_a_key(cx: &mut TestAppContext) {
    let root = folder("left");
    let (editing, cx) = opened(&root, cx);
    let data = root.join("data");
    typed(&editing, "mine\n", cx);
    cx.update(|_, cx| keep(&data, cx));
    let left: Vec<Left> = serde_json::from_slice(&std::fs::read(data.join(LEFT)).unwrap()).unwrap();
    assert_eq!(left, [Left { folder: root.join("shop"), path: "notes.txt".into(), text: "mine\n".into() }]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(data.join(LEFT)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    cx.update(|_, cx| read_left(data.clone(), cx));
    cx.run_until_parked();
    let shop = Root::Here(root.join("shop"));
    let waits = cx.update(|_, cx| waiting(&shop, "notes.txt", cx)).unwrap();
    cx.update(|_, cx| done_with(&waits, cx));
    assert!(cx.update(|_, cx| waiting(&shop, "notes.txt", cx)).is_none());

    // A made-up key of the shape that the filter knows.
    typed(&editing, "AKIAABCDEFGHIJKLMNOP\n", cx);
    cx.update(|_, cx| keep(&data, cx));
    assert!(!data.join(LEFT).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[gpui_kit::test]
fn edit_in_the_menu_of_another_file_opens_it_and_begins(cx: &mut TestAppContext) {
    let root = folder("menu");
    std::fs::write(root.join("shop/other.txt"), "three\n").unwrap();
    let shared = made_up(&root, cx);
    cx.update(gpui_kit::init);
    let (files, cx) = cx.add_window_view(|window, cx| {
        let rich = Rich::new(cx);
        let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
        FilesView::new(shared, talk, window, cx)
    });
    files.update_in(cx, |files, window, cx| {
        files.width = px(600.); // It is measured with the next frame, which never comes in a test.
        files.show(Some(Root::Here(root.join("shop"))), "session:a", window, cx);
        files.open("notes.txt".into(), None, window, cx);
        files.edit_path("other.txt".into(), window, cx);
    });
    for _ in 0..4 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.update(|_, _| ());
    }
    files.read_with(cx, |files, cx| {
        let editing = files.editor(cx).expect("it began").read(cx);
        assert_eq!((editing.path.as_str(), editing.editor.read(cx).value().as_ref()), ("other.txt", "three\n"));
    });
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

/// The page with the file open, in a window with the dialog layer and the keys of the app.
pub(in crate::files_view) fn page_in_a_window<'a>(
    root: &std::path::Path,
    cx: &'a mut TestAppContext,
) -> (Entity<FilesView>, &'a mut VisualTestContext) {
    let shared = made_up(root, cx);
    cx.update(|cx| {
        gpui_kit::init(cx);
        bind_keys(cx);
        cx.bind_keys([KeyBinding::new("escape", StopEditing, Some("Editing"))]);
    });
    let files = std::rc::Rc::new(std::cell::RefCell::new(None));
    let put = files.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let rich = Rich::new(cx);
        let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
        let page = cx.new(|cx| FilesView::new(shared, talk, window, cx));
        *put.borrow_mut() = Some(page.clone());
        gpui_kit::component::Root::new(page, window, cx)
    });
    let files = files.borrow_mut().take().unwrap();
    files.update_in(cx, |files, window, cx| {
        files.width = px(600.); // It is measured with the next frame, which never comes in a test.
        files.show(Some(Root::Here(root.join("shop"))), "session:a", window, cx);
        files.open("notes.txt".into(), None, window, cx);
    });
    drawn(cx);
    (files, cx)
}

pub(in crate::files_view) fn drawn(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.update(|window, cx| window.render_frame(cx));
    }
}

fn press(key: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.press(key, cx));
    drawn(cx);
}

fn begins_with_e(files: &Entity<FilesView>, cx: &mut VisualTestContext) -> Entity<Editing> {
    files.update_in(cx, |files, window, cx| files.focus_handle(cx).focus(window, cx));
    press("e", cx);
    files.read_with(cx, |files, cx| files.editor(cx).cloned()).expect("E begins")
}

#[gpui_kit::test]
fn escape_and_stop_editing_leave_without_a_question_when_nothing_waits(cx: &mut TestAppContext) {
    let root = folder("leave");
    let (files, cx) = page_in_a_window(&root, cx);
    let gone = |cx: &mut VisualTestContext| {
        assert!(files.read_with(cx, |files, cx| files.editor(cx).is_none()));
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    };
    begins_with_e(&files, cx);
    press("escape", cx);
    gone(cx);
    begins_with_e(&files, cx);
    cx.update(|window, cx| window.click("stop-editing", cx));
    drawn(cx);
    gone(cx);

    let editing = begins_with_e(&files, cx);
    typed(&editing, "mine\n", cx);
    press(if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" }, cx);
    assert_eq!(std::fs::read_to_string(root.join("shop/notes.txt")).unwrap(), "mine\n");
    press("escape", cx);
    gone(cx);
    let editing = begins_with_e(&files, cx);
    typed(&editing, "again\n", cx);
    press(if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" }, cx);
    cx.update(|window, cx| window.click("stop-editing", cx));
    drawn(cx);
    gone(cx);
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn a_card_floats_over_the_file_and_the_text_stays_where_it_was(cx: &mut TestAppContext) {
    let root = folder("card");
    let (files, cx) = page_in_a_window(&root, cx);
    let first_row = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let rows = window.find_all("source");
            rows.iter().map(|row| f32::from(row.bounds().top())).fold(f32::MAX, f32::min)
        })
    };
    let before = first_row(cx);
    let left = Left { folder: root.join("shop"), path: "notes.txt".into(), text: "mine\n".into() };
    cx.update(|_, cx| cx.set_global(Waiting(vec![left], None)));
    files.update(cx, |_, cx| cx.notify());
    drawn(cx);
    let card = cx.update(|window, _| window.find("left").bounds());
    assert_eq!(first_row(cx), before, "the kept text");
    let page = cx.update(|window, _| window.viewport_size());
    assert!(card.bottom() < page.height && card.size.width <= px(420.), "{card:?} at the bottom of {page:?}");

    cx.update(|_, cx| cx.set_global(Waiting(Vec::new(), None)));
    let editing = begins_with_e(&files, cx);
    let top =
        |cx: &mut VisualTestContext| editing.read_with(cx, |editing, cx| editing.editor.read(cx).input_bounds().top());
    let before = top(cx);
    editing.update(cx, |editing, cx| {
        editing.failed = Some("Made-up reason.".into());
        cx.notify();
    });
    files.update(cx, |_, cx| cx.notify());
    drawn(cx);
    assert!(cx.update(|window, _| window.try_find("failed").is_some()));
    assert_eq!(top(cx), before, "a save that failed");
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn an_empty_file_can_be_edited_and_a_binary_one_cannot(cx: &mut TestAppContext) {
    let root = folder("empty");
    std::fs::write(root.join("shop/a.cpp"), "").unwrap();
    std::fs::write(root.join("shop/old.env"), "").unwrap();
    std::fs::write(root.join("shop/data.bin"), [0, 1, 2]).unwrap();
    let (files, cx) = page_in_a_window(&root, cx);
    let open = |path: &str, cx: &mut VisualTestContext| {
        files.update_in(cx, |files, window, cx| files.open(path.into(), None, window, cx));
        drawn(cx);
        files.read_with(cx, |files, _| files.refusal())
    };
    assert_eq!(open("data.bin", cx).as_deref(), Some("This file is binary."));
    assert_eq!(open("a.cpp", cx), None);
    cx.update(|window, cx| window.double_click("empty", cx));
    drawn(cx);
    files.read_with(cx, |files, cx| assert_eq!(files.editor(cx).expect("it began").read(cx).path, "a.cpp"));
    cx.update(|window, cx| window.input("int main() {}\n", cx));
    files.update(cx, |files, cx| files.save_edit(false, cx));
    drawn(cx);
    assert_eq!(std::fs::read_to_string(root.join("shop/a.cpp")).unwrap(), "int main() {}\n");
    cx.update(|window, cx| window.press("escape", cx));
    cx.update(|window, _| assert!(window.try_find("empty").is_none(), "it is no longer empty"));
    drawn(cx);
    files.read_with(cx, |files, _| assert!(matches!(&files.shown, Some(Shown { body: Body::Lines(_), .. }))));
    // Nothing in it is covered yet, and what is written in it is once it is out of sight.
    assert_eq!(open("old.env", cx), None);
    cx.update(|window, cx| window.press("e", cx));
    drawn(cx);
    files.read_with(cx, |files, cx| assert!(files.editor(cx).expect("it began").read(cx).covered));
    cx.update(|window, cx| window.input("KEY=made-up\n", cx));
    files.update(cx, |files, cx| files.save_edit(false, cx));
    drawn(cx);
    open("a.cpp", cx);
    assert!(open("old.env", cx).is_some_and(|why| why.starts_with("Show the values")));
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn a_new_file_opens_for_writing_and_is_never_called_empty(cx: &mut TestAppContext) {
    let root = folder("new");
    std::fs::create_dir(root.join("shop/src")).unwrap();
    std::fs::write(root.join("shop/src/cart.rs"), "fn main() {}\n").unwrap();
    let (files, cx) = page_in_a_window(&root, cx);
    files.update_in(cx, |files, window, cx| files.refresh(window, cx));
    for (within, name) in [("", "a.cpp"), ("src", "b.rs"), ("", ".env")] {
        files.update_in(cx, |files, window, cx| {
            files.browse(window, cx);
            files.begin(What::New { within: within.into(), folder: false }, window, cx);
        });
        drawn(cx);
        cx.update(|window, cx| {
            window.input(name, cx);
            window.press("enter", cx);
        });
        for _ in 0..3 {
            while cx.executor().tick() {
                cx.update(|window, cx| {
                    window.render_frame(cx);
                    assert!(window.try_find("empty").is_none(), "{name} is called empty");
                });
            }
            cx.executor().advance_clock(Duration::from_secs(1));
        }
        let path = What::New { within: within.into(), folder: false }.path(name);
        cx.update(|window, cx| window.input("x", cx));
        files.read_with(cx, |files, cx| {
            let editing = files.editor(cx).expect("it opened for writing").read(cx);
            assert_eq!((editing.path.as_str(), editing.editor.read(cx).value().as_ref()), (path.as_str(), "x"));
        });
        // Without a change Escape goes back to the page.
        cx.update(|window, cx| window.press("backspace", cx));
        cx.update(|window, cx| window.press("escape", cx));
        drawn(cx);
        cx.update(|window, _| assert!(window.try_find("empty").is_some(), "{name}"));
        assert!(root.join("shop").join(path).is_file());
        files.update_in(cx, |files, window, cx| files.open("notes.txt".into(), None, window, cx));
        drawn(cx);
    }
    let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
}
