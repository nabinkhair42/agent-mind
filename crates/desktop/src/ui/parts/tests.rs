use super::toast::Toasts;
use super::*;
// The kit has a `test` of its own.
use core::prelude::v1::test;

struct Page;

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        shape("shape", window, cx, |_| div().debug_selector(|| "shape".into()).size_full().into_any_element())
    }
}

fn window(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Page);
        gpui_kit::base::Root::new(page, window, cx)
    });
    cx
}

#[test]
fn each_key_of_a_shortcut_has_a_cap() {
    let mac = cfg!(target_os = "macos");
    let of = |keys| faces(&Keystroke::parse(keys).unwrap());
    assert_eq!(
        of(if mac { "cmd-shift-b" } else { "ctrl-shift-b" }),
        if mac { ["⇧", "⌘", "B"] } else { ["Ctrl", "Shift", "B"] }
    );
    assert_eq!(of(if mac { "cmd-," } else { "ctrl-," }), if mac { ["⌘", ","] } else { ["Ctrl", ","] });
    assert_eq!(of("alt-pageup"), [if mac { "⌥" } else { "Alt" }, "Page Up"]);
    assert_eq!(of("escape"), ["Esc"]);
}

#[gpui_kit::test]
fn a_toast_changes_in_place_and_leaves_only_when_it_worked(cx: &mut TestAppContext) {
    let cx = window(cx);
    let count = |cx: &mut VisualTestContext| cx.update(|window, cx| window.notifications(cx).len());
    let pass = |cx: &mut VisualTestContext, seconds| {
        for _ in 0..seconds * 10 {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
    };
    cx.update(|window, cx| {
        window.activate_window();
        Toast::new("task", Tone::Busy, "Starting").show(window, cx);
        Toast::new("open", Tone::Bad, "Not opened").show(window, cx);
    });
    pass(cx, 20);
    assert_eq!(count(cx), 2, "what runs and what failed stays");
    cx.update(|window, cx| Toast::new("task", Tone::Good, "Started").show(window, cx));
    assert_eq!(count(cx), 2, "it is the same one");
    cx.update(|window, cx| {
        cx.default_global::<Toasts>().pointed = Some("task".into());
        Toast::new("quit", Tone::Busy, "Quitting").show(window, cx);
        Toast::close(&"quit".into(), window, cx);
    });
    pass(cx, 20);
    assert_eq!(count(cx), 2, "the pointer holds it, also when another one closes");
    cx.update(|_, cx| cx.default_global::<Toasts>().pointed = Some("of a window that is gone".into()));
    pass(cx, 7);
    assert_eq!(count(cx), 1);
    cx.update(|window, cx| Toast::close(&"open".into(), window, cx));
    pass(cx, 1);
    assert_eq!(count(cx), 0);
}

#[gpui_kit::test]
fn a_short_wait_shows_no_shape(cx: &mut TestAppContext) {
    let cx = window(cx);
    let seen = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.debug_bounds("shape").is_some()
    };
    assert!(!seen(cx));
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert!(!seen(cx));
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert!(seen(cx));
}
