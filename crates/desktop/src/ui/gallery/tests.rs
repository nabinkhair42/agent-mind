use super::*;
// The kit has a `test` of its own.
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::pictures::Sent;
use core::prelude::v1::test;
use gpui_kit::component::Root;

struct Page;

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The third is no longer there.
fn picture(n: i64) -> Place {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(40, 20).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let read = move || Ok(if n == 3 { Sent::Gone } else { Sent::Bytes(png.clone()) });
    Place::Shot(Which::Of(Whose::Message(n), 0), Shot::new(format!("{n}.png"), false, read))
}

fn step(id: &str, ix: usize) -> Place {
    let which = Which::Of(Whose::Step(Arc::new(("session:other".into(), id.into()))), ix);
    let Place::Shot(_, shot) = picture(9) else { unreachable!() };
    Place::Shot(which, shot)
}

fn with(name: &str, opened: Place, cx: &mut TestAppContext, act: impl FnOnce(Entity<Gallery>, &mut VisualTestContext)) {
    let data = std::env::temp_dir().join(format!("agentmind-gallery-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let folders = agentmind_engine::Folders { data: data.clone(), ..Default::default() };
    let backend = Arc::new(Backend::open(folders).unwrap());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let files = cx.new(|_| crate::ui::files::Files::default());
    let spot = files.read_with(cx, |files, _| files.spot(&backend, "session:none".into(), 7));
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Page);
        Root::new(page, window, cx)
    });
    let Place::Shot(which, shot) = opened else { unreachable!() };
    let view = cx.update(|window, cx| Gallery::open(shot, spot, which, window, cx));
    cx.run_until_parked();
    act(view, cx);
    let _ = std::fs::remove_dir_all(data); // Windows does not delete an open file.
}

fn now(view: &Entity<Gallery>, cx: &VisualTestContext) -> (String, String) {
    view.read_with(cx, |this, _| {
        let sign = |slot: &Slot| match slot {
            Slot::One { seen: Seen::Yes(_), .. } => 'x',
            Slot::One { seen: Seen::Gone(_), .. } => '!',
            Slot::One { .. } => '.',
            Slot::Ask(_) | Slot::Unknown => '?',
        };
        (this.count(), this.slots.iter().map(sign).collect())
    })
}

#[gpui_kit::test]
fn the_keys_go_through_all_pictures_and_far_ones_leave_memory(cx: &mut TestAppContext) {
    with("keys", picture(2), cx, |view, cx| {
        assert_eq!(now(&view, cx), ("".into(), "x".into()), "alone it has no count");
        cx.update(|window, cx| view.update(cx, |this, cx| this.arrange((1..=6).map(picture).collect(), window, cx)));
        cx.run_until_parked();
        let mut press = |keys: &str| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            let (count, held) = now(&view, cx);
            format!("{count} {held}")
        };
        assert_eq!(press("left"), "1 of 6 xx....");
        assert_eq!(press("left"), "1 of 6 xx....", "it does not begin again at the other end");
        assert_eq!(press("right right"), "3 of 6 .x!x..", "one that is gone can be passed");
        assert_eq!(press("end"), "6 of 6 ....xx");
        assert_eq!(press("right"), "6 of 6 ....xx");
        assert_eq!(press("home"), "1 of 6 xx....");
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    });
}

#[gpui_kit::test]
fn the_pictures_of_a_message_that_waits_are_there_from_the_start(cx: &mut TestAppContext) {
    with("waits", picture(1), cx, |view, cx| {
        drop(view);
        let shots = [1, 2, 4].map(picture).map(|place| if let Place::Shot(_, shot) = place { shot } else { panic!() });
        let view = cx.update(|window, cx| Gallery::of(shots.into(), 1, window, cx));
        cx.run_until_parked();
        assert_eq!(now(&view, cx), ("2 of 3".into(), "xxx".into()));
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        assert_eq!(now(&view, cx).0, "3 of 3");
    });
}

#[gpui_kit::test]
fn a_total_stands_there_only_once_the_other_device_told_all(cx: &mut TestAppContext) {
    with("asked", step("b", 1), cx, |view, cx| {
        let mut told = |act: &dyn Fn(&mut Gallery, &mut Window, &mut Context<Gallery>)| {
            cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    act(this, window, cx);
                    // The test answers itself.
                    this.asking = Task::ready(());
                })
            });
            cx.run_until_parked();
            now(&view, cx)
        };
        // It belongs to the steps before message 7, which only the other device knows.
        let places = || vec![picture(1), Place::Ask(7), picture(7), Place::Ask(8), picture(8)];
        assert_eq!(told(&|this, window, cx| this.arrange(places(), window, cx)), ("".into(), ".?xx?.".into()));
        let steps = || Some(vec![step("a", 0), step("b", 0), step("b", 1)]);
        assert_eq!(told(&|this, window, cx| this.answered(7, steps(), window, cx)), ("4".into(), "..xxx?.".into()));
        assert_eq!(told(&|this, window, cx| this.step(1, window, cx)), ("5".into(), "...xx?.".into()));
        assert_eq!(told(&|this, window, cx| this.step(1, window, cx)).0, "5", "what comes next is not known yet");
        assert_eq!(told(&|this, window, cx| this.answered(8, None, window, cx)), ("5".into(), "...xx?x".into()));
        assert_eq!(told(&|this, window, cx| this.step(1, window, cx)).0, "", "its place is not known");
    });
}

#[gpui_kit::test]
fn one_swipe_goes_to_one_picture(cx: &mut TestAppContext) {
    with("swipe", picture(1), cx, |view, cx| {
        cx.update(|window, cx| view.update(cx, |this, cx| this.arrange((1..=6).map(picture).collect(), window, cx)));
        let mut wheel = |x: f32, y: f32, touch_phase| {
            // Also on a slow computer.
            cx.update(|_, cx| view.update(cx, |this, _| this.moved = Instant::now()));
            cx.simulate_event(ScrollEvent {
                position: point(px(20.), px(300.)),
                delta: ScrollDelta::Pixels(point(px(x), px(y))),
                touch_phase,
                ..Default::default()
            });
            cx.run_until_parked();
            view.read_with(cx, |this, _| this.at)
        };
        assert_eq!(wheel(-30., 0., TouchPhase::Started), 0);
        assert_eq!([wheel(-30., 0., TouchPhase::Moved), wheel(-300., 0., TouchPhase::Moved)], [1, 1]);
        assert_eq!([wheel(-60., 0., TouchPhase::Started), wheel(0., -90., TouchPhase::Started)], [2, 2]);
        assert_eq!(wheel(60., 0., TouchPhase::Started), 1);
    });
}
