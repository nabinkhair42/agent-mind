use super::*;
use core::prelude::v1::test;
use gpui_kit::component::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, point, px, size};
use std::cell::{Cell, RefCell};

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
        let below = match chosen.len() {
            0 => vec![Row::Soon("Looking for models".into())],
            1 => std::iter::once(Row::Item(item("GPT"))).chain((0..20).map(|_| Row::Item(item("Older")))).collect(),
            _ => vec![Row::Line("It is not installed".into())],
        };
        agents.into_iter().chain([Row::Below]).chain(below).collect()
    };
    let (at, cx) = cx.add_window_view(|_, _| At::default());
    let owner = cx.update(|window, cx| {
        let owner = cx.new(|_| Vec::new());
        At::show(&at, point(px(20.), px(20.)), "Agent", &owner, rows, window, cx);
        owner
    });
    cx.run_until_parked();
    let stands = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let menu = at.read_with(cx, |at, cx| at.0.as_ref().unwrap().menu.read(cx).panels[0]);
        cx.update(|window, _| (menu, window.find_all(("choice-0", 1usize))[0].bounds()))
    };
    let before = stands(cx);
    cx.simulate_keystrokes("down down enter");
    assert_eq!(stands(cx), before, "twenty models scroll in the room of the line that stood there");
    assert_eq!(
        at.read_with(cx, |at, cx| at.0.as_ref().map(|open| open.menu.read(cx).lit.clone())),
        Some(vec![Some(1)]),
        "open, and where it was"
    );
    owner.update(cx, |all, cx| {
        all.push("Codex");
        cx.notify();
    });
    assert_eq!(stands(cx), before, "a sentence too");
    owner.update(cx, |all, cx| {
        all.pop();
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down enter");
    assert_eq!(owner.read_with(cx, |all, _| all.clone()), ["Codex", "GPT"]);
    assert!(at.read_with(cx, |at, _| at.0.is_none()), "the model closes it");
}

#[gpui_kit::test]
fn a_second_menu_keeps_the_keyboard_when_the_first_one_closes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    struct Page([Entity<At>; 2], FocusHandle);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().track_focus(&self.1).children(self.0.clone())
        }
    }
    let (page, cx) = cx.add_window_view(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Page([cx.new(|_| At::default()), cx.new(|_| At::default())], focus)
    });
    let [first, second] = page.read_with(cx, |page, _| page.0.clone());
    let show = |at: &Entity<At>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let rows = |_: &Entity<()>, _: &mut App| vec![Row::Item(Item::new("Pin", IconName::Check, |_, _| {}))];
            let owner = cx.new(|_| ());
            At::show(at, point(px(20.), px(20.)), "Session", &owner, rows, window, cx);
        });
    };
    show(&first, cx);
    cx.run_until_parked();
    // As a right press outside of the first one does, all before the first one hears that it is closed.
    cx.update(|window, cx| {
        let menu = first.read(cx).0.as_ref().unwrap().menu.clone();
        menu.update(cx, |_, cx| cx.emit(DismissEvent));
        let rows = |_: &Entity<()>, _: &mut App| vec![Row::Item(Item::new("Pin", IconName::Check, |_, _| {}))];
        let owner = cx.new(|_| ());
        At::show(&second, point(px(20.), px(20.)), "Session", &owner, rows, window, cx);
    });
    cx.run_until_parked();
    let open = |cx: &mut VisualTestContext| [&first, &second].map(|at| at.read_with(cx, |at, _| at.is_open()));
    assert_eq!(open(cx), [false, true]);
    cx.simulate_keystrokes("escape");
    assert_eq!(open(cx), [false, false]);
}

/// A list of models can come while the pointer is on its way.
#[gpui_kit::test]
fn a_move_over_a_menu_whose_rows_are_gone_does_nothing(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let (at, cx) = cx.add_window_view(|_, _| At::default());
    cx.update(|window, cx| {
        let owner = cx.new(|_| ());
        let rows = |_: &Entity<()>, _: &mut App| vec![Row::Item(Item::new("Pin", IconName::Check, |_, _| {}))];
        At::show(&at, point(px(20.), px(20.)), "Models", &owner, rows, window, cx);
        let menu = at.read(cx).0.as_ref().unwrap().menu.clone();
        menu.update(cx, |menu, cx| {
            menu.pointed(2, 0, point(px(1.), px(1.)), cx);
            assert_eq!(menu.lit, [None]);
        });
    });
}

#[gpui_kit::test]
fn a_long_menu_beside_is_searched(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let took = Rc::new(RefCell::new(Vec::new()));
    let log = took.clone();
    let rows = move |count: usize| {
        let log = log.clone();
        move |_: &Entity<()>, _: &mut App| {
            let project = |ix| {
                let (log, name) = (log.clone(), format!("team/app-{ix}"));
                Row::Item(Item::new(name.clone(), IconName::Folder, move |_, _| log.borrow_mut().push(name.clone())))
            };
            let log = log.clone();
            let edit = Item::new("Edit", IconName::Check, move |_, _| log.borrow_mut().push("Edit".into()));
            let to = Item {
                name: "Move to".into(),
                beside: (0..count).map(project).collect(),
                find: Some("Find a project"),
                ..Item::default()
            };
            vec![Row::Item(Item { letter: Some("E"), ..edit }), Row::Item(to)]
        }
    };
    let (at, cx) = cx.add_window_view(|_, _| At::default());
    let show = |count: usize, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let owner = cx.new(|_| ());
            At::show(&at, point(px(20.), px(20.)), "Wish", &owner, rows(count), window, cx);
        });
        cx.run_until_parked();
    };
    let state = |cx: &mut VisualTestContext| {
        at.read_with(cx, |at, cx| {
            let menu = at.0.as_ref()?.menu.read(cx);
            Some((menu.lit.clone(), menu.field.is_some(), menu.found(menu.lit.len() - 1, cx).len()))
        })
    };
    show(FEW, cx);
    cx.simulate_keystrokes("down down right");
    assert_eq!(state(cx), Some((vec![Some(1), Some(0)], false, FEW)), "a short one has no field");
    cx.simulate_keystrokes("escape");

    show(12, cx);
    cx.simulate_keystrokes("down down right");
    assert_eq!(state(cx), Some((vec![Some(1), Some(0)], true, 12)));
    let panel =
        |cx: &mut VisualTestContext| at.read_with(cx, |at, cx| at.0.as_ref().map(|open| open.menu.read(cx).panels[1]));
    let whole = panel(cx);
    cx.simulate_input("TEAM 1");
    assert_eq!(panel(cx), whole, "the field stays where it is");
    assert_eq!(state(cx), Some((vec![Some(1), Some(1)], true, 3)), "1, 10 and 11, in any case");
    cx.simulate_keystrokes("down");
    assert_eq!(state(cx), Some((vec![Some(1), Some(10)], true, 3)), "past the rows that do not fit");
    cx.simulate_keystrokes("left");
    assert_eq!(state(cx), Some((vec![Some(1), Some(10)], true, 3)), "within the words");
    cx.simulate_keystrokes("enter");
    assert_eq!((state(cx), took.borrow().join(" ")), (None, "team/app-10".into()));

    show(12, cx);
    cx.simulate_keystrokes("down down right");
    cx.simulate_input("e none");
    assert_eq!(state(cx), Some((vec![Some(1), None], true, 0)), "the letter of a row is a letter here");
    cx.simulate_keystrokes("enter");
    assert_eq!(took.borrow().len(), 1, "nothing was found, so nothing is taken");
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace left");
    assert_eq!(state(cx), Some((vec![Some(1)], false, 2)), "back in the first menu");
    cx.simulate_keystrokes("e");
    assert_eq!((state(cx), took.borrow().last().cloned()), (None, Some("Edit".into())), "which has the keyboard again");
}

#[gpui_kit::test]
fn the_menu_of_a_button_is_searched_too_and_gives_the_keyboard_back(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    struct Page(Entity<Opener>, Rc<RefCell<Vec<usize>>>);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let took = self.1.clone();
            let rows = move |_: &Entity<Self>, _: &mut App| {
                let model = |ix: usize| {
                    let took = took.clone();
                    Row::Item(Item::new(format!("model {ix}"), IconName::Check, move |_, _| took.borrow_mut().push(ix)))
                };
                let beside = (0..30).map(model).collect();
                let find = Some("Find a model");
                vec![Row::Item(Item { name: "More models".into(), beside, find, ..Item::default() })]
            };
            let button = Button::new("models").label("Models");
            div().size_full().child(Opens::new("menu", "Models", &cx.entity(), rows, button).opener(&self.0))
        }
    }
    let took = Rc::new(RefCell::new(Vec::new()));
    let (page, cx) = cx.add_window_view(|_, cx| Page(cx.new(Opener::new), took.clone()));
    cx.run_until_parked();
    cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("down right");
    cx.simulate_input("27");
    cx.simulate_keystrokes("enter");
    assert_eq!(took.borrow().as_slice(), [27]);
    let button = page.read_with(cx, |page, cx| (page.0.read(cx).is_open(), page.0.read(cx).button.clone()));
    assert!(!button.0 && cx.update(|window, _| button.1.is_focused(window)));
}

#[gpui_kit::test]
fn a_menu_beside_stays_open_with_what_was_typed_while_its_rows_change_their_order(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let turned = Rc::new(Cell::new(false));
    let rows = {
        let turned = turned.clone();
        move |_: &Entity<()>, _: &mut App| {
            let mut projects: Vec<_> =
                (0..12).map(|ix| Row::Item(Item::new(format!("team/app-{ix}"), IconName::Folder, |_, _| ()))).collect();
            let mut rows = vec![Row::Item(Item {
                name: "Move to".into(),
                beside: Vec::new(),
                find: Some("Find a project"),
                ..Item::default()
            })];
            if turned.get() {
                projects.reverse();
                rows.insert(0, Row::Item(Item::new("Pin", IconName::Check, |_, _| ())));
            }
            if let Row::Item(to) = rows.last_mut().unwrap() {
                to.beside = projects;
            }
            rows
        }
    };
    let (at, cx) = cx.add_window_view(|_, _| At::default());
    let owner = cx.update(|window, cx| {
        let owner = cx.new(|_| ());
        At::show(&at, point(px(20.), px(20.)), "Wish", &owner, rows, window, cx);
        owner
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down right");
    cx.simulate_input("app-1");
    let state = |cx: &mut VisualTestContext| {
        at.read_with(cx, |at, cx| {
            let menu = at.0.as_ref()?.menu.read(cx);
            let typed = menu.typed(menu.lit.len() - 1, cx).to_string();
            Some((menu.item(0)?.name.to_string(), menu.item(1)?.name.to_string(), typed))
        })
    };
    let was = state(cx);
    assert_eq!(was, Some(("Move to".into(), "team/app-1".into(), "app-1".into())));
    turned.set(true);
    owner.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(state(cx), was, "the same rows are lit, and the words stay");
}
