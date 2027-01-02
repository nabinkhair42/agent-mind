use super::*;
use crate::ui::session_view::SessionView;
use agentmind_desktop::graph::{Agent, State};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use std::sync::Mutex;
// The kit has a `test` of its own.
use core::prelude::v1::test;

/// The answers come from threads of their own, which the clock of a test does not know.
fn until(thread: &Entity<Thread>, cx: &mut TestAppContext) {
    let begun = Instant::now();
    while thread.read_with(cx, |thread, _| thread.running.is_some()) {
        assert!(begun.elapsed() < Duration::from_secs(20), "no answer");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_question_has_those_that_were_answered_before_it_and_can_be_stopped(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (thread, got) = (cx.new(|_| Thread::default()), Arc::new(Mutex::new(Vec::new())));
    let ask = |question: &str, quote: Option<&str>, hangs: bool, cx: &mut TestAppContext| {
        let got = got.clone();
        let answers = move |whole: String, stop: &AtomicBool| {
            got.lock().unwrap().push(whole);
            while hangs && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if hangs {
                got.lock().unwrap().push("ended".into());
            }
            Ok(("Because of rounding.".into(), "2026-01-31 14:05".into()))
        };
        thread.update(cx, |thread, cx| thread.ask(question, quote.map(String::from), Vec::new(), answers, cx));
    };
    ask("Why cents? password=zebrafish1", None, false, cx);
    until(&thread, cx);
    ask("And why now?", None, true, cx);
    thread.update(cx, |thread, cx| thread.end(Answer::Stopped, cx));
    let begun = Instant::now();
    while got.lock().unwrap().last().is_none_or(|last| last != "ended") {
        assert!(begun.elapsed() < Duration::from_secs(20), "the copy hears of the stop");
        std::thread::sleep(Duration::from_millis(5));
    }
    ask("Since when?", None, false, cx);
    until(&thread, cx);
    ask("Why there?", Some("The total is rounded in cart.rs."), false, cx);
    until(&thread, cx);
    let got = got.lock().unwrap();
    let about = got.last().unwrap();
    assert!(
        about.ends_with("About this answer of yours:\n\n> The total is rounded in cart.rs.\n\nWhy there?"),
        "{about}"
    );
    let got = &got[..got.len() - 1];
    assert_eq!(got[0], "Why cents? password=[secret removed: password]");
    let last = got.last().unwrap();
    assert!(last.contains("Why cents?") && last.contains("rounding") && last.ends_with("Since when?"), "{last}");
    assert!(!last.contains("And why now?"), "nobody answered that one");
    thread.read_with(cx, |thread, _| {
        assert!(matches!(
            thread.all.iter().map(|one| one.answer.as_ref()).collect::<Vec<_>>()[..],
            [Some(Answer::Said(..)), Some(Answer::Stopped), Some(Answer::Said(..)), Some(Answer::Said(..))]
        ));
    });
}

#[gpui_kit::test]
fn the_command_in_the_prompt_box_never_reaches_the_agent(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let data = std::env::temp_dir().join(format!("agentmind-aside-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        crate::changes_view::bind_keys(cx);
        crate::ui::bind_keys(Default::default(), cx);
    });
    let (mut view, all) = (None, shared.clone());
    let of = |id: &str, agent| {
        Arc::new(Session { id: id.into(), agent: Some(agent), state: State::Working, ..Session::default() })
    };
    let first = of("session:a", Agent::Claude);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| SessionView::new(all, first.clone(), window, cx));
        page.update(cx, |page, cx| {
            page.watch(true, window, cx);
            page.open(first, None, window, cx);
        });
        view = Some(page.clone());
        Root::new(page, window, cx)
    });
    let view = view.unwrap();
    cx.simulate_resize(size(px(1200.), px(800.)));
    let send = |text: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let composer = view.read(cx).composer().clone();
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        });
        cx.run_until_parked();
        cx.simulate_input(text);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    };
    let sent = |id: &str| shared.drafts().next(id).is_some();
    let threads = |id: &str, cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Threads>().0[id].clone());

    send("/btw Why cents?", cx);
    let thread = threads("session:a", cx);
    until(&thread, cx);
    thread.read_with(cx, |thread, _| {
        assert_eq!(thread.all[0].asked, "Why cents?");
        assert!(matches!(&thread.all[0].answer, Some(Answer::Failed(why)) if why.contains("not on this computer")));
    });
    assert!(!sent("session:a"));
    assert_eq!(shared.drafts().text("session:a"), "");
    // The keyboard is in the box of the tab, and Escape brings it back.
    cx.simulate_input("And");
    assert_eq!(shared.drafts().text("session:a aside"), "And");
    assert_eq!(shared.drafts().text("session:a"), "");
    // Up before the first letter brings back the question before, and Down the draft.
    cx.simulate_keystrokes("home up");
    cx.run_until_parked();
    assert_eq!(shared.drafts().text("session:a aside"), "And", "the draft waits");
    let shown =
        |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).aside().read(cx).chooser.read(cx).whole(cx));
    assert_eq!(shown(cx), "Why cents?");
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_eq!(shown(cx), "And");
    // A picture that is dropped on the tab goes into the box of the tab, also right after a key.
    let file = data.join("cart.png");
    image::RgbaImage::new(4, 4).save(&file).unwrap();
    let position = cx.update(|window, _| window.find("clear-aside").bounds().center());
    let paths = ExternalPaths([file].into_iter().collect());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
    let draft = shared.drafts().text("session:a aside").to_string();
    assert_eq!(&*pictures::noted(&draft), "[Picture]\nAnd");
    assert_eq!(shared.drafts().text("session:a"), "");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.simulate_input("Go on");
    assert_eq!(shared.drafts().text("session:a"), "Go on");
    // An answer goes above that, and stays there.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.composer().clone().update(cx, |box_, cx| box_.quote("Two\nlines", window, cx)))
    });
    cx.run_until_parked();
    assert_eq!(shared.drafts().text("session:a"), "> Two\n> lines\n\nGo on");
    assert!(!sent("session:a"));

    // One that cannot answer says so, and the words stay for a follow-up.
    cx.update(|window, cx| view.update(cx, |view, cx| view.open(of("session:b", Agent::Copilot), None, window, cx)));
    send("/btw Why cents?", cx);
    assert!(!sent("session:b") && threads("session:b", cx).read_with(cx, |thread, _| thread.all.is_empty()));
    // Enter types a line too, but only in a test.
    assert_eq!(shared.drafts().text("session:b").trim_end(), "/btw Why cents?");
    assert_eq!(cx.update(|window, _| window.find_all("send").len()), 1, "the tab has no box");
    let _ = std::fs::remove_dir_all(data); // Windows does not delete an open file.
}

#[gpui_kit::test]
fn the_button_below_an_answer_puts_it_above_the_box_of_the_side_chat(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let data = std::env::temp_dir().join(format!("agentmind-quote-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        crate::changes_view::bind_keys(cx);
        crate::ui::bind_keys(Default::default(), cx);
    });
    let session = Arc::new(Session {
        id: "session:a".into(),
        agent: Some(Agent::Claude),
        state: State::Working,
        ..Session::default()
    });
    let (mut view, all) = (None, shared.clone());
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| SessionView::new(all, session.clone(), window, cx));
        page.update(cx, |page, cx| {
            page.watch(true, window, cx);
            page.open(session, None, window, cx);
        });
        view = Some(page.clone());
        Root::new(page, window, cx)
    });
    let view = view.unwrap();
    cx.simulate_resize(size(px(1200.), px(800.)));
    let aside = cx.update(|_, cx| view.read(cx).aside().clone());
    let quote = |cx: &mut VisualTestContext| aside.read_with(cx, |aside, _| aside.quote.clone());
    let about = |answer: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.ask_about(answer, window, cx)));
        cx.run_until_parked();
    };

    about("The total is rounded.", cx);
    assert_eq!(quote(cx).as_deref(), Some("The total is rounded."));
    assert!(
        cx.update(|window, cx| aside.read(cx).input.focus_handle(cx).is_focused(window)),
        "the cursor is in the box"
    );
    cx.simulate_input("Where?");
    about("It is in cart.rs.", cx);
    assert_eq!(quote(cx).as_deref(), Some("It is in cart.rs."), "another answer takes its place");
    let typed = |cx: &mut VisualTestContext| cx.update(|_, cx| aside.read(cx).chooser.read(cx).whole(cx));
    assert_eq!(typed(cx), "Where?", "what was typed stays");

    cx.update(|window, cx| window.click("take-quote-out", cx));
    cx.run_until_parked();
    assert_eq!(quote(cx), None);
    assert_eq!(typed(cx), "Where?");

    about("It is in cart.rs.", cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let thread = cx.update(|_, cx| cx.global::<Threads>().0["session:a"].clone());
    until(&thread, cx);
    assert_eq!(quote(cx), None, "it went with the question");
    thread.read_with(cx, |thread, _| {
        assert_eq!(thread.all[0].asked, "Where?");
        assert_eq!(thread.all[0].quote.as_deref(), Some("It is in cart.rs."));
    });
    assert!(cx.update(|window, _| window.find_all(("quoted", 0usize)).len()) == 1, "the list shows the quote");
    let _ = std::fs::remove_dir_all(data);
}
