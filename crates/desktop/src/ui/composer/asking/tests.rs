use super::*;
use agentmind_desktop::graph::Choice;
use gpui_kit::test::TestWindowExt as _;
use std::cell::RefCell;
use std::rc::Rc;
// The kit has a `test` of its own.
use core::prelude::v1::test;

fn question(text: &str, many: bool) -> AskedQuestion {
    let choice = |name: &str| Choice { name: name.into(), about: "Made up".into(), ..Choice::default() };
    AskedQuestion {
        text: text.into(),
        choices: vec![choice("Red"), choice("Blue")],
        many,
        own: true,
        ..AskedQuestion::default()
    }
}

fn said(picks: &[usize], words: &str) -> Said {
    Said { picks: picks.into(), words: words.into() }
}

#[gpui_kit::test]
fn questions_are_answered_one_after_the_other_with_the_keyboard_or_a_click(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let asks = vec![question("Which one?", false), question("Which ones?", true)];
    let (asking, cx) = cx.add_window_view(|window, cx| {
        let asking = Asking::new("q".into(), asks, window, cx);
        asking.focus(window, cx);
        asking
    });
    let answers = Rc::new(RefCell::new(Vec::new()));
    let heard = answers.clone();
    let _watch = cx.update(|_, cx| {
        cx.subscribe(&asking, move |_, Answered(all): &Answered, _| heard.borrow_mut().push(all.clone()))
    });
    let at = |cx: &mut VisualTestContext| asking.read_with(cx, |asking, _| (asking.at, asking.lit));

    // A number alone answers nothing.
    cx.simulate_keystrokes("2");
    assert_eq!(at(cx), (0, Some(1)));
    cx.simulate_keystrokes("up down enter");
    assert_eq!(at(cx), (1, None));
    // Several are ticked first, and Enter goes on. The first question can be changed until then.
    cx.simulate_keystrokes("1 left");
    assert_eq!(at(cx), (0, None));
    cx.simulate_keystrokes("down enter 2 enter");
    assert_eq!(*answers.borrow(), [vec![said(&[0], ""), said(&[0, 1], "")]]);
    cx.simulate_keystrokes("1 enter");
    assert_eq!(answers.borrow().len(), 1, "it answers once");

    // Own words take the place of a choice, and stand beside several.
    asking.update_in(cx, |asking, window, cx| {
        (asking.sent, asking.said) = (false, vec![Said::default(); 2]);
        asking.turn(0, window, cx);
        asking.words.update(cx, |words, cx| words.set_value("Green", window, cx));
        asking.next(window, cx);
        asking.pick(0, window, cx);
        asking.words.update(cx, |words, cx| words.set_value("and green", window, cx));
    });
    cx.run_until_parked();
    cx.update(|window, _| assert_eq!(window.find_all("answer-it")[0].label().unwrap(), "Answer"));
    asking.update_in(cx, |asking, window, cx| asking.next(window, cx));
    assert_eq!(answers.borrow()[1], [said(&[], "Green"), said(&[0], "and green")]);
}
