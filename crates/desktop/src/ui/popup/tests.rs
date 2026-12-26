use super::*;
use core::prelude::v1::test;
use gpui_kit::component::IconName;
use gpui_kit::{Bounds, point, px, size};
use std::cell::RefCell;

#[test]
fn the_menu_beside_stays_open_while_the_pointer_moves_to_it() {
    let menu = |x: f32| Bounds::new(point(px(x), px(100.)), size(px(100.), px(200.)));
    let at = |x: f32, y: f32| point(px(x), px(y));
    assert!(heads_for(at(100., 110.), at(120., 130.), menu(200.)), "across the rows below");
    assert!(heads_for(at(300., 110.), at(280., 130.), menu(50.)), "also to the other side");
    assert!(!heads_for(at(100., 110.), at(101., 130.), menu(200.)), "down the list");
    assert!(
        !heads_for(at(100., 110.), at(100., 140.), menu(200.))
            && !heads_for(at(120., 110.), at(100., 112.), menu(200.))
    );
}

#[gpui_kit::test]
fn the_keyboard_passes_what_is_not_possible_and_a_letter_takes_its_row(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let took = Rc::new(RefCell::new(Vec::new()));
    let log = took.clone();
    let rows = move |_: &Entity<()>, _: &mut App| {
        let item = |name: &'static str| {
            let log = log.clone();
            Item::new(name, IconName::Check, move |_, _| log.borrow_mut().push(name))
        };
        let copy = Item { take: None, beside: vec![Row::Item(item("Title"))], ..item("Copy") };
        vec![
            Row::Item(Item { off: true, letter: Some("P"), ..item("Pin") }),
            Row::Rule,
            Row::Item(copy),
            Row::Item(Item { letter: Some("A"), loses: true, ..item("Archive") }),
        ]
    };
    let (at, cx) = cx.add_window_view(|_, _| At::default());
    let show = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let owner = cx.new(|_| ());
            At::show(&at, point(px(20.), px(20.)), "Session", &owner, rows.clone(), window, cx);
        });
        cx.run_until_parked();
    };
    let lit = |cx: &mut VisualTestContext| {
        at.read_with(cx, |at, cx| at.0.as_ref().map(|open| open.menu.read(cx).lit.clone()))
    };
    show(cx);
    cx.simulate_keystrokes("down");
    assert_eq!(lit(cx), Some(vec![Some(2)]), "past what is off and the rule");
    cx.simulate_keystrokes("right");
    assert_eq!(lit(cx), Some(vec![Some(2), Some(0)]));
    cx.simulate_keystrokes("left p");
    assert_eq!((lit(cx), took.borrow().len()), (Some(vec![Some(2)]), 0), "a letter does not get around that either");
    cx.simulate_keystrokes("up up a");
    assert_eq!((lit(cx), took.borrow().as_slice()), (None, &["Archive"][..]));
    show(cx);
    cx.simulate_keystrokes("down right enter");
    assert_eq!((lit(cx), took.borrow().as_slice()), (None, &["Archive", "Title"][..]));
    show(cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(lit(cx), None);
}

#[gpui_kit::test]
fn a_menu_stays_open_after_the_agent_and_goes_on_with_its_models(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let rows = |owner: &Entity<Vec<&'static str>>, cx: &mut App| {
        let (chosen, item) = (owner.read(cx).clone(), |name: &'static str| {
            let owner = owner.clone();
            Item::new(name, IconName::Check, move |_, cx| {
                owner.update(cx, |all, cx| {
                    all.push(name);
                    cx.notify();
                })
            })
        });
        let agents = ["Claude Code", "Codex"]
            .map(|name| Row::Item(Item { stays: true, now: chosen.last() == Some(&name), ..item(name) }));
        let below = if chosen.is_empty() { Row::Soon("Looking for models".into()) } else { Row::Item(item("GPT")) };
        agents.into_iter().chain([Row::Rule, below]).collect()
    };
    let (at, cx) = cx.add_window_view(|_, _| At::default());
    let owner = cx.update(|window, cx| {
        let owner = cx.new(|_| Vec::new());
        At::show(&at, point(px(20.), px(20.)), "Agent", &owner, rows, window, cx);
        owner
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down down enter");
    assert_eq!(
        at.read_with(cx, |at, cx| at.0.as_ref().map(|open| open.menu.read(cx).lit.clone())),
        Some(vec![Some(1)]),
        "open, and where it was"
    );
    cx.simulate_keystrokes("down enter");
    assert_eq!(owner.read_with(cx, |all, _| all.clone()), ["Codex", "GPT"]);
    assert!(at.read_with(cx, |at, _| at.0.is_none()), "the model closes it");
}
