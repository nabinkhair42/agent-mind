//! The whole window, used from the keyboard.

use super::*;
use crate::ui::results::tests::session;
use crate::ui::updates::Updates;
use agentmind_desktop::graph::{Agent, State};
use agentmind_desktop::layout::{LastTask, Layout};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use std::rc::Rc;
// The kit has a `test` of its own.
use core::prelude::v1::test;

/// The window with one open and one finished session, both made up. It starts no agent and writes nothing outside of a
/// temporary folder.
fn window<'a>(name: &str, high: f32, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let root = std::env::temp_dir().join(format!("agentmind-keys-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let backend = agentmind_desktop::app::App::open(agentmind_engine::Folders { data: root, ..Default::default() });
    let shared = Shared {
        backend: Arc::new(backend.unwrap()),
        drafts: Default::default(),
        said: Rc::default(),
        // Keeps the drafts of this test out of the person's own folder.
        saving: Rc::new(Cell::new(true)),
        busy: Rc::default(),
        layout: Rc::default(),
        listed: Rc::default(),
        name: Rc::default(),
        // The New task page asks the agent of the last task for its models. For this one nothing is started: VS Code would
        // have to run.
        last: Rc::new(LastTask { agent: Agent::Copilot.name().into(), ..LastTask::default() }.into()),
        // All are known, so the window starts none to find out.
        starters: Rc::new(STARTS.to_vec().into()),
        sessions: Rc::default(),
        tabs: Rc::default(),
        tab_row: Default::default(),
        kept: Default::default(),
        gone: Rc::default(),
        terminals: Rc::default(),
        updates: cx.new(|cx| Updates::new(Rc::default(), cx)),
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
    let all = Overview { sessions, apart: vec![], projects: vec![], today: "2026-01-31".into(), own: vec![] };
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

/// Goes on with Tab until this has the keyboard.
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
    // The rows of the sidebar have the keyboard now.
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
        // The keys of the window work again.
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
