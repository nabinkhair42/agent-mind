use super::*;
use crate::ui::icons;
use crate::ui::updates::Updates;
use agentmind_desktop::app::App as Backend;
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
        composer.show(Arc::new(session), window, cx);
        composer
    });
    let mut button = |turn: Option<&str>, text: &str| {
        composer.update_in(cx, |composer, window, cx| {
            composer.works(turn.map(String::from), cx);
            composer.input.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, _| {
            window.find_all("send").first().map(|button| button.label().unwrap().to_string()).unwrap_or_default()
        })
    };
    assert_eq!(
        [button(None, ""), button(Some("t"), ""), button(Some("t"), "And the coupon?")],
        ["", "Stop the agent", "Send the follow-up"],
        "where nobody can stop it from here there is no button"
    );
    // A stop that is on its way stands there also for a page that was opened since.
    composer.update_in(cx, |composer, window, cx| {
        composer.input.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        let stopping = Session { state: State::Stopping, ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.show(Arc::new(stopping), window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.find_all("send")[0].label().unwrap().to_string(), "Stop the agent");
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
    std::fs::remove_dir_all(data).unwrap();
}
