use super::*;
use crate::ui::results::tests::session;
use agentmind::store::{Store, Wish};
use agentmind_desktop::app::{Approval, Plan};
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
    let tabs = std::array::from_fn(|ix| ix < 2);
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

fn in_shop(id: &str) -> Arc<Session> {
    Arc::new(Session { state: State::Ready, at: now(), project: "shop".into(), ..(*session(id, "Cart")).clone() })
}

/// The page of one of two sessions of a project, with only the tab Wishes open.
fn open_wishes(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Shared {
    let tabs = std::array::from_fn(|ix| ix == 9);
    shell.update(cx, |shell, _| shell.shared.layout.set(Layout { panel_open: true, tabs, ..Layout::default() }));
    let sessions = vec![in_shop("session:c"), in_shop("session:d")];
    let overview = Overview { sessions, today: "2026-01-31".into(), ..Overview::default() };
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.show(Ok(overview), window, cx)));
    go(Go::Session("session:c".into()), shell, cx);
    shell.read_with(cx, |shell, _| shell.shared.clone())
}

fn label(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let id = SharedString::from(id.to_string());
    cx.update(|window, _| window.find_all(id).first().and_then(|found| found.label().map(|label| label.to_string())))
}

fn click(id: &str, cx: &mut VisualTestContext) {
    let id = SharedString::from(id.to_string());
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_tab_has_the_wishes_of_its_session_and_takes_new_ones(cx: &mut TestAppContext) {
    let (shell, cx) = window("wish-tab", 800., cx);
    let shared = open_wishes(&shell, cx);
    shared.backend.add_wish("session:d", "Of the other").unwrap();
    let words = |id: &str, cx: &mut VisualTestContext| {
        let all = shared.wishes.read_with(cx, |list, _| list.of(&in_shop(id)));
        all.iter().map(|entry| entry.wish.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(label("Wishes", cx).as_deref(), Some("Wishes"), "without a number");
    for text in ["Dark icons", "Light icons"] {
        click("add-wish", cx);
        cx.simulate_input(text);
        press("enter", cx);
    }
    assert_eq!(words("session:c", cx), ["Dark icons", "Light icons"]);
    assert_eq!(words("session:d", cx), ["Of the other"]);
    assert_eq!(label("Wishes", cx).as_deref(), Some("Wishes, 2"));
    // The last one has the keyboard: it goes up, and Enter opens it for new words.
    press("alt-up", cx);
    assert_eq!(words("session:c", cx), ["Light icons", "Dark icons"]);
    press("enter", cx);
    cx.simulate_input(" for all");
    press("enter", cx);
    assert_eq!(words("session:c", cx)[0], "Light icons for all");
    press("enter", cx);
    cx.simulate_input(" and more");
    press("escape", cx);
    assert_eq!(words("session:c", cx)[0], "Light icons for all", "Escape leaves it as it was");
    // A half-written one waits for its own session.
    click("add-wish", cx);
    cx.simulate_input("Half");
    go(Go::Session("session:d".into()), &shell, cx);
    click("add-wish", cx);
    cx.simulate_input("Whole");
    go(Go::Session("session:c".into()), &shell, cx);
    click("add-wish", cx);
    cx.simulate_input(" done");
    click("save-wish", cx);
    assert_eq!(words("session:c", cx).last().unwrap(), "Half done");
    assert_eq!(shared.drafts().text("session:d wish"), "Whole");
    click("pause-wishes", cx);
    assert_eq!(label("pause-wishes", cx).as_deref(), Some("Let the list go on"));
    // On the page of a new task there is no such tab.
    go(Go::NewTask, &shell, cx);
    assert_eq!(label("Wishes", cx), None);
}

#[gpui_kit::test]
fn an_agents_wish_needs_a_yes_and_an_old_one_is_taken_in(cx: &mut TestAppContext) {
    let (shell, cx) = window("wish-yes", 800., cx);
    let shared = open_wishes(&shell, cx);
    let wish = |id: &str, session: &str, writer: &str| Wish {
        id: id.repeat(32),
        session: session.into(),
        project: if session.is_empty() { "shop".into() } else { String::new() },
        text: format!("Wish {id}"),
        writer: writer.into(),
        changed: 1,
        ..Wish::default()
    };
    let store = Store::open(&shared.backend.data().join("graph.db")).unwrap();
    [wish("a", "c", "Cart"), wish("b", "", "")].iter().for_each(|wish| store.merge_wish(wish).unwrap());
    let all = shared.backend.overview().unwrap().wishes;
    shared.wishes.update(cx, |list, cx| list.take(all, cx));
    cx.run_until_parked();
    assert_eq!(label("Wishes", cx).as_deref(), Some("Wishes, 1"));
    let (theirs, old) = ("a".repeat(32), "b".repeat(32));
    click(&format!("allow-{theirs}"), cx);
    click(&format!("take-{old}"), cx);
    let all = shared.wishes.read_with(cx, |list, _| list.of(&in_shop("session:c")));
    assert!(all.len() == 2 && all.iter().all(|entry| entry.wish.may_run()));
    assert_eq!(label(&format!("allow-{theirs}"), cx), None);
}

/// An agent wants something, and the window hears of it. `what` is a `Wants`.
fn asks(id: i64, what: &str, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let approval = Approval {
        id,
        session: "a".into(),
        what: serde_json::from_str(what).unwrap(),
        plan: Some(Plan { task: "Draw a page".into(), ..Plan::default() }),
        program: String::new(),
        known: true,
        waits: false,
        at: String::new(),
    };
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let Some(Ok(overview)) = &mut shell.overview else { panic!("it was shown") };
            overview.approvals = vec![approval];
            shell.ask_approvals(window, cx)
        })
    });
    wait(cx);
}

const LEADS: &str = r#"{"Lead":{"student":"Coupon"}}"#;

fn asked(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn a_question_that_comes_by_itself_takes_no_key_for_a_yes(cx: &mut TestAppContext) {
    let (shell, cx) = window("asks", 800., cx);
    asks(1, LEADS, &shell, cx);
    press("enter space a enter", cx);
    assert!(asked(cx), "nobody went to a button");
    press("escape", cx);
    wait(cx);
    assert!(!asked(cx), "Escape is a no");
    asks(2, LEADS, &shell, cx);
    tab_to("yes", cx);
    press("enter", cx);
    wait(cx);
    assert!(!asked(cx));

    // Who writes goes on writing.
    go(Go::NewTask, &shell, cx);
    let field =
        |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused_input(cx).map(|on| on.focus_handle(cx)));
    let before = field(cx).expect("the page begins in its field");
    asks(3, LEADS, &shell, cx);
    assert!(asked(cx));
    assert_eq!(field(cx), Some(before.clone()));
    press("enter", cx);
    assert!(asked(cx));
    tab_to("not-now", cx);
    press("enter", cx);
    wait(cx);
    assert!(!asked(cx));
    assert_eq!(field(cx), Some(before));
}

#[gpui_kit::test]
fn the_page_with_the_card_has_no_dialog_until_the_person_leaves_it(cx: &mut TestAppContext) {
    const STARTS: &str = r#"{"Start":{"task":"Draw a page"}}"#;
    let (shell, cx) = window("no-dialog", 800., cx);
    asks(1, STARTS, &shell, cx);
    assert!(asked(cx), "on the board");
    press("escape", cx);
    wait(cx);
    go(Go::Session("session:a".into()), &shell, cx);
    asks(2, STARTS, &shell, cx);
    assert!(!asked(cx), "its card stands on this page");
    for away in [Go::Settings(Page::General), Go::Session("session:b".into()), Go::Board, Go::NewTask] {
        go(Go::Session("session:a".into()), &shell, cx);
        assert!(!asked(cx));
        go(away, &shell, cx);
        assert!(asked(cx));
        cx.update(|window, cx| {
            window.close_dialog(cx);
            shell.update(cx, |shell, _| shell.asked_already.clear())
        });
        wait(cx);
    }
    go(Go::Session("session:a".into()), &shell, cx);
    asks(3, LEADS, &shell, cx);
    assert!(asked(cx), "a control room has no card");
}
