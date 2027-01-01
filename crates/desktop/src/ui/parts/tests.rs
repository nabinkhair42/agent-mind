use super::toast::Toasts;
use super::*;
use core::prelude::v1::test;
use gpui_kit::component::WindowExt as _;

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

fn count(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.notifications(cx).len())
}

fn pass(cx: &mut VisualTestContext, seconds: usize) {
    for _ in 0..seconds * 10 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_toast_changes_in_place_and_leaves_only_when_it_worked(cx: &mut TestAppContext) {
    let cx = window(cx);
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
fn in_a_pile_those_behind_show_their_title_until_the_pointer_opens_it(cx: &mut TestAppContext) {
    let cx = window(cx);
    let behind = |key: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let toast = cx.global::<Toasts>().all.get(&SharedString::from(key)).unwrap().upgrade().unwrap();
            toast.read(cx).behind(window, cx)
        })
    };
    cx.update(|window, cx| {
        Toast::new("long", Tone::Bad, "Not sent")
            .about("A reason\nof\nmany\nlines")
            .act("Retry", |_, _| {})
            .show(window, cx);
        Toast::new("short", Tone::Busy, "Sending").show(window, cx);
    });
    assert_eq!((behind("long", cx), behind("short", cx)), (true, false));
    cx.update(|window, cx| Toast::new("long", Tone::Bad, "Still not sent").show(window, cx));
    assert!(behind("long", cx), "a change keeps its place");
    cx.update(|_, cx| cx.default_global::<Toasts>().pointed = Some("short".into()));
    assert!(!behind("long", cx), "the pointer opens the pile");
    cx.update(|window, cx| Toast::close(&"short".into(), window, cx));
    assert!(!behind("long", cx), "it is in front now");
}

#[gpui_kit::test]
fn a_toast_with_a_button_stays_longer_and_the_time_stands_still_while_it_waits(cx: &mut TestAppContext) {
    let cx = window(cx);
    let left = |key: &'static str, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let toast = cx.global::<Toasts>().all.get(&SharedString::from(key))?.upgrade()?;
            toast.read(cx).time_left(cx)
        })
    };
    cx.update(|window, cx| {
        window.activate_window();
        Toast::new("plain", Tone::Good, "Sent").show(window, cx);
        Toast::new("undo", Tone::Good, "Archived").act("Undo", |_, _| {}).show(window, cx);
        Toast::new("failed", Tone::Bad, "Not opened").show(window, cx);
    });
    assert_eq!(left("plain", cx), Some(1.));
    assert_eq!(left("undo", cx), None, "one with a button has no line");
    assert_eq!(left("failed", cx), None, "one that failed has no time");
    pass(cx, 2);
    cx.update(|_, cx| cx.default_global::<Toasts>().pointed = Some("failed".into()));
    let stands = left("plain", cx);
    assert!(stands.is_some_and(|left| left > 0.5 && left < 0.7), "{stands:?}");
    pass(cx, 20);
    assert_eq!((left("plain", cx), count(cx)), (stands, 3), "the pointer holds the time of all");
    cx.update(|_, cx| cx.set_reduce_motion(true));
    assert_eq!(left("plain", cx), None, "no line for somebody who wants less motion");
    cx.update(|_, cx| cx.default_global::<Toasts>().pointed = None);
    pass(cx, 4);
    assert_eq!(count(cx), 2, "five seconds, without those that it waited");
    pass(cx, 3);
    assert_eq!(count(cx), 2);
    pass(cx, 2);
    assert_eq!(count(cx), 1, "ten seconds with a button");
    pass(cx, 20);
    assert_eq!(count(cx), 1, "what failed stays");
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

#[gpui_kit::test]
fn the_toasts_come_down_when_the_card_goes_with_its_page(cx: &mut TestAppContext) {
    struct Files(bool);
    impl Render for Files {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            forget_card_unless_drawn(window, cx);
            let card = div().absolute().bottom_0().right_0().w(px(300.)).h(px(80.));
            let card = card.on_prepaint(|bounds, window, cx| keep_clear_of_card(Some(bounds), window, cx));
            div().size_full().relative().when(self.0, |d| d.child(card))
        }
    }
    cx.update(gpui_kit::init);
    let (files, cx) = cx.add_window_view(|_, _| Files(true));
    cx.run_until_parked();
    let bottom = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.theme().notification.margins.bottom);
    assert!(bottom(cx) > theme::TOAST_EDGE, "above the card");
    files.update(cx, |files, cx| {
        files.0 = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(bottom(cx), theme::TOAST_EDGE, "another tab, and nothing said that the card is gone");
}
