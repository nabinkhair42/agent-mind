use super::*;
use crate::ui::icons;
use crate::ui::updates::Updates;
use agentmind_desktop::app::{App as Backend, Blocked};
use agentmind_desktop::graph::{Kind, State};
use gpui_kit::test::TestWindowExt as _;
use std::cell::Cell;
use std::rc::Rc;
// The kit has a `test` of its own.
use core::prelude::v1::test;

#[gpui_kit::test]
fn an_empty_box_stops_the_turn_that_runs_and_one_with_text_sends(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-stop-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let backend =
        Arc::new(Backend::open(agentmind_engine::Folders { data: data.clone(), ..Default::default() }).unwrap());
    // `saving` keeps the drafts of this test out of the person's own folder.
    let shared = Shared {
        backend,
        drafts: Default::default(),
        said: Rc::default(),
        saving: Rc::new(Cell::new(true)),
        busy: Rc::default(),
        layout: Rc::default(),
        listed: Rc::default(),
        starters: Rc::default(),
        name: Rc::default(),
        last: Rc::default(),
        sessions: Rc::default(),
        tabs: Rc::default(),
        tab_row: Default::default(),
        kept: Default::default(),
        gone: Rc::default(),
        terminals: Rc::default(),
        updates: cx.new(|cx| Updates::new(Rc::default(), cx)),
    };
    cx.update(gpui_kit::init);
    let session = Session {
        id: "session:a".into(),
        title: "Count".into(),
        project: "shop".into(),
        at: 0,
        state: State::Working,
        ..Default::default()
    };
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(shared, window, cx);
        composer.show(Arc::new(session.clone()), window, cx);
        composer
    });
    let mut button = |turn: Option<&str>, ended: bool, text: &str| {
        composer.update_in(cx, |composer, window, cx| {
            composer.works(turn.map(String::from), ended, cx);
            composer.input.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, _| {
            window.find_all("send").first().map(|button| button.label().unwrap().to_string()).unwrap_or_default()
        })
    };
    assert_eq!(
        [button(None, false, ""), button(Some("t"), false, ""), button(Some("t"), false, "And the coupon?")],
        ["Stop it in its agent", "Stop the agent", "Send the follow-up"],
        "where nobody can stop it from here the button says where"
    );
    assert_eq!(
        button(None, true, ""),
        "Send the follow-up",
        "the page saw the end before the list of sessions says it"
    );
    // A stop that is on its way stands there also for a page that was opened since.
    composer.update_in(cx, |composer, window, cx| {
        composer.works(None, false, cx);
        composer.input.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        let stopping = Session { state: State::Stopping, ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.show(Arc::new(stopping), window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.find_all("send")[0].label().unwrap().to_string(), "Stopping");
    });
    assert!(icons::Icons.load("stop.svg").unwrap().is_some());
    // What it asks stands above the box, and only who may answer has the buttons.
    let mut asks = |open| {
        let asked = Permission {
            id: "p".into(),
            open,
            lasting: open.then(|| "Bash(cargo *)".into()),
            question: false,
            kind: Kind::Ran,
            about: "cargo publish".into(),
            text: "cargo publish".into(),
            asks: Vec::new(),
            reads: Vec::new(),
        };
        composer.update(cx, |composer, cx| composer.asks(Some(asked), false, cx));
        cx.run_until_parked();
        cx.update(|window, _| {
            (
                window.find_all("permission")[0].label().unwrap().to_string(),
                window.find_all("allow").len()
                    + window.find_all("allow-session").len()
                    + window.find_all("lasting").len(),
                window.find_all("deny").len(),
            )
        })
    };
    assert_eq!([asks(true), asks(false)], [1, 0].map(|n| ("The agent wants to run this".to_string(), 3 * n, n)));
    // All of a long command can be read from its answers, before one is given.
    composer.update(cx, |composer, cx| {
        let mut long = composer.permission.clone().unwrap();
        (long.open, long.text) = (true, "cargo publish\n".repeat(80));
        composer.asks(Some(long), false, cx);
    });
    cx.run_until_parked();
    for _ in 0..12 {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        if cx.update(|window, _| window.find_all("deny")[0].try_focused() == Ok(Some(true))) {
            break;
        }
    }
    let at = |cx: &mut VisualTestContext| composer.read_with(cx, |composer, _| composer.asked.offset().y);
    assert_eq!(at(cx), px(0.));
    cx.dispatch_action(crate::ui::PageDown);
    assert!(at(cx) < px(0.));
    cx.dispatch_action(crate::ui::PageUp);
    assert_eq!(at(cx), px(0.));

    // A copied message has the names of a session and a file as words, and pasted they are chips again.
    std::fs::write(data.join("cart.rs"), "").unwrap();
    let words = "@\"Start From Zero\" and @cart.rs, not @gone.rs";
    composer.update_in(cx, |composer, window, cx| {
        let named = Session { id: "session:b".into(), title: "Start From Zero".into(), ..Session::default() };
        composer.shared.sessions.replace(vec![Arc::new(named)]);
        let here = Session { folder: Some(data.clone()), ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.input.update(cx, |input, cx| input.set_value(words.to_string(), window, cx));
        composer.chooser.update(cx, |chooser, cx| {
            chooser.aim(Some(chooser::Target::session(&here)), window, cx);
            chooser.recognize(window, cx);
        });
    });
    cx.run_until_parked();
    composer.read_with(cx, |composer, cx| {
        let input = composer.input.read(cx);
        let chips: Vec<_> = input.tokens().iter().map(|token| words[token.range()].to_string()).collect();
        assert_eq!((chips, &*input.value()), (vec!["@\"Start From Zero\"".into(), "@cart.rs".to_string()], words));
        assert_eq!(composer.chooser.read(cx).named(cx)[0].id, "session:b");
    });

    // A closed box says why, and where the person can go on. Not into a folder that is gone.
    let mut way = |blocked: Option<Blocked>| {
        let blocked = blocked.map(|why| why.to_string());
        let closed = Session {
            state: State::Closed,
            agent: Some(Agent::Codex),
            folder: Some("/none/shop".into()),
            blocked,
            ..Session::clone(&session)
        };
        composer.update_in(cx, |composer, window, cx| {
            composer.input.update(cx, |input, cx| input.set_value("", window, cx));
            composer.show(Arc::new(closed), window, cx);
            assert!(!composer.open());
        });
        cx.run_until_parked();
        cx.update(|window, _| window.find_all("open-in").len())
    };
    assert_eq!([way(None), way(Some(Blocked::UpdateCodex)), way(Some(Blocked::FolderGone))], [1, 1, 0]);
    std::fs::remove_dir_all(data).unwrap();
}
