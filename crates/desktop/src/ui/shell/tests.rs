use super::*;
use crate::ui::results::tests::session;
use agentmind_desktop::graph::{Agent, State};
use agentmind_desktop::layout::{LastTask, Layout};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use std::rc::Rc;
// The kit has a `test` of its own.
use core::prelude::v1::test;

/// It starts no agent and writes nothing outside of a temporary folder.
fn window<'a>(name: &str, high: f32, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let root = std::env::temp_dir().join(format!("agentmind-keys-{name}-{}", std::process::id()));
    let shared = Shared {
        // The New task page asks the agent of the last task for its models. For this one VS Code would have to run.
        last: Rc::new(LastTask { agent: Agent::Copilot.name().into(), ..LastTask::default() }.into()),
        // All are known, so the window starts none to find out.
        starters: Rc::new(STARTS.to_vec().into()),
        ..Shared::made_up(root, cx)
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        crate::changes_view::bind_keys(cx);
        crate::ui::bind_keys(Default::default(), cx);
    });
    let mut shell = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| Shell::new(shared, async_channel::bounded(1), window, cx));
        shell = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(high)));
    cx.run_until_parked();
    let shell = shell.unwrap();
    let finished = session("session:b", "Coupon");
    let open = Arc::new(Session { state: State::Ready, at: now(), ..(*session("session:a", "Cart")).clone() });
    let sessions = vec![open, finished];
    let all = Overview { sessions, today: "2026-01-31".into(), ..Overview::default() };
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            // The store of this test has none of these sessions, and would take them away again.
            shell._reading = Task::ready(());
            // The place of the window would be kept in the person's own folder.
            shell.placing = Task::ready(());
            // The page of a session would ask each of them for its models.
            shell.shared.starters.borrow_mut().clear();
            shell.show(Ok(all), window, cx)
        })
    });
    cx.run_until_parked();
    (shell, cx)
}

/// Down and up again, because a button is pressed when the key comes up.
fn press(keys: &str, cx: &mut VisualTestContext) {
    for key in keys.split(' ') {
        cx.update(|window, cx| window.press(key, cx));
        cx.run_until_parked();
    }
}

fn tab_to(what: &str, cx: &mut VisualTestContext) {
    let mut seen = Vec::new();
    for _ in 0..60 {
        press("tab", cx);
        let on = cx.update(|window, _| {
            window
                .find_all(SharedString::from(what.to_string()))
                .iter()
                .any(|found| found.try_focused() == Ok(Some(true)))
        });
        if on {
            return;
        }
        seen.push(cx.update(|window, cx| window.focused(cx)));
    }
    panic!("Tab never comes to {what}: {seen:?}");
}

fn go(to: Go, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.go(to, window, cx)));
    cx.run_until_parked();
}

/// Waits until a closed dialog has given the keyboard back, and what was lost was found again.
fn wait(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(GIVES_BACK * 2);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn enter_presses_the_button_that_has_the_keyboard_and_not_the_row_beside_it(cx: &mut TestAppContext) {
    let (shell, cx) = window("enter", 800., cx);
    tab_to("older", cx);
    let older = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find_all("older")[0].label().unwrap_or_default().to_string())
    };
    assert_eq!(older(cx), "Older sessions");
    press("enter", cx);
    assert_eq!(older(cx), "Only the last 7 days");
    // The arrow keys have a card and a row to go to, which Enter opens only from there.
    press("tab tab tab", cx);
    tab_to("settings", cx);
    press("enter", cx);
    assert!(shell.read_with(cx, |shell, _| shell.settings.is_some() && shell.session.is_none()));
    press("escape", cx);
    press("down enter", cx);
    assert!(shell.read_with(cx, |shell, _| shell.settings.is_none() && shell.session.is_some()));
}

#[gpui_kit::test]
fn the_page_gets_the_keyboard_when_what_had_it_goes_away(cx: &mut TestAppContext) {
    let (shell, cx) = window("lost", 800., cx);
    let on =
        |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx).filter(|on| on.is_rendered(window)));
    let pages = [Go::Board, Go::Session("session:a".into()), Go::Settings(Page::General)];
    for (page, shown) in pages.into_iter().zip([(false, false), (false, true), (true, true)]) {
        go(page, &shell, cx);
        cx.update(|window, cx| Toast::new("made-up", Tone::Bad, "It did not work").show(window, cx));
        wait(cx);
        tab_to("close", cx);
        press("escape", cx);
        wait(cx);
        assert!(cx.update(|window, _| window.find_all("close").is_empty()), "Escape closes it");
        let page = on(cx).expect("the page has it");
        assert_eq!(shell.read_with(cx, |shell, _| (shell.settings.is_some(), shell.session.is_some())), shown);
        press("secondary-k", cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        press("escape", cx);
        wait(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(on(cx), Some(page), "the search gives it back to where it was");
    }
}

#[gpui_kit::test]
fn a_click_on_another_tab_does_not_leave_the_keyboard_in_the_list_that_went(cx: &mut TestAppContext) {
    let (shell, cx) = window("tabs", 800., cx);
    // Changes and Commits are open.
    let tabs = [true, true, false, false, false, false, false];
    shell.update(cx, |shell, _| shell.shared.layout.set(Layout { panel_open: true, tabs, ..Layout::default() }));
    go(Go::Session("session:a".into()), &shell, cx);
    tab_to("Commits", cx);
    press("enter", cx);
    let there = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.focused(cx).is_some_and(|focus| focus.is_rendered(window)))
    };
    assert!(there(cx));
    cx.update(|window, cx| window.click("Changes", cx));
    cx.run_until_parked();
    assert!(there(cx), "the panel has it, and not the list of the commits, out of sight");
}

#[gpui_kit::test]
fn a_session_has_its_card_also_for_the_arrow_keys(cx: &mut TestAppContext) {
    let (shell, cx) = window("card", 800., cx);
    let sidebar = shell.read_with(cx, |shell, _| shell.sidebar.clone());
    cx.update(|window, cx| sidebar.focus_handle(cx).focus(window, cx));
    let card = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        sidebar.read_with(cx, |sidebar, _| sidebar.has_card())
    };
    press("down", cx);
    assert!(!card(cx), "a project has none");
    press("down", cx);
    assert!(card(cx));
    press("up", cx);
    assert!(!card(cx));
}

#[gpui_kit::test]
fn page_down_moves_settings_from_the_list_beside_them(cx: &mut TestAppContext) {
    let (shell, cx) = window("pages", 400., cx);
    go(Go::Settings(Page::General), &shell, cx);
    let top = |cx: &mut VisualTestContext| cx.update(|window, _| window.find_all("needs-you")[0].bounds().top());
    let before = top(cx);
    press("pagedown", cx);
    let after = top(cx);
    assert!(after < before, "from {before} to {after}");
    press("pageup pageup", cx);
    assert_eq!(top(cx), before);
    // In the box of a session the text cursor would take them.
    go(Go::Session("session:a".into()), &shell, cx);
    let did = Rc::new(Cell::new(false));
    let told = did.clone();
    let _watch = cx.update(|_, cx| {
        cx.observe_keystrokes(move |event, window, _| {
            let boxed = window.context_stack().iter().any(|context| context.contains("Input"));
            told.set(boxed && event.action.as_ref().is_some_and(|action| action.partial_eq(&crate::ui::PageDown)));
        })
    });
    press("pagedown", cx);
    assert!(did.get());
}

#[gpui_kit::test]
fn a_wish_is_put_down_on_the_board_and_opens_with_its_words(cx: &mut TestAppContext) {
    let (shell, cx) = window("wish", 800., cx);
    let shared = shell.read_with(cx, |shell, _| shell.shared.clone());
    shared.drafts().write(crate::ui::new_task::DRAFT, "Fix the cart".into());
    let there =
        |what: &'static str, cx: &mut VisualTestContext| cx.update(|window, _| !window.find_all(what).is_empty());
    assert!(!there("add-wish", cx), "without a wish there is no column");
    for words in ["Dark icons", "Light icons"] {
        tab_to(if there("add-wish", cx) { "add-wish" } else { "first-wish" }, cx);
        press("enter", cx);
        cx.simulate_input(words);
        press("enter", cx);
    }
    let words = |cx: &mut VisualTestContext| {
        let all = shared.wishes.read_with(cx, |list, _| list.of(None));
        all.iter().map(|entry| entry.wish.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(words(cx), ["Dark icons", "Light icons"]);
    assert!(there("add-wish", cx) && !there("first-wish", cx));
    // The last one has the keyboard. It goes up, and the arrows go to the other cards and back.
    press("alt-up", cx);
    assert_eq!(words(cx), ["Light icons", "Dark icons"]);
    press("right left enter", cx);
    let box_text = |cx: &mut VisualTestContext| shell.read_with(cx, |shell, cx| shell.task.read(cx).words(cx));
    assert!(shell.read_with(cx, |shell, _| shell.writing));
    assert_eq!(box_text(cx), "Light icons");
    go(Go::NewTask, &shell, cx);
    assert_eq!(box_text(cx), "Fix the cart", "the draft waited");
}
