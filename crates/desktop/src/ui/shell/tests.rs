use super::*;
use crate::ui::popup::{Item, Row};
use crate::ui::results::tests::session;
use crate::ui::shortcuts;
use agentmind::store::{Store, Wish};
use agentmind_desktop::app::{Approval, Model, Plan};
use agentmind_desktop::drafts::Another;
use agentmind_desktop::graph::{Agent, State};
use agentmind_desktop::layout::{Front, LastTask, Layout, WhereLeft};
use agentmind_desktop::task::Picked;
use agentmind_desktop::update::{ProviderState, ProviderUpdate};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use std::rc::Rc;
// The kit has a `test` of its own.
use core::prelude::v1::test;

/// It starts no agent and writes nothing outside of a temporary folder.
fn window<'a>(name: &str, high: f32, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_left(name, high, (WhereLeft::default(), Layout::default()), cx)
}

/// `left` is where the window was left before.
fn window_left<'a>(
    name: &str,
    high: f32,
    (left, layout): (WhereLeft, Layout),
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let root = std::env::temp_dir().join(format!("agentmind-keys-{name}-{}", std::process::id()));
    let shared = Shared {
        // The New task page asks the agent of the last task for its models. For this one VS Code would have to run.
        last: Rc::new(LastTask { agent: Agent::Copilot.name().into(), ..LastTask::default() }.into()),
        // All are known, so the window starts none to find out.
        starters: Rc::new(STARTS.to_vec().into()),
        left: Rc::new(left.into()),
        layout: Rc::new(layout.into()),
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
            // Answered already, so no question about the import holds anything back.
            shell.import = Some(Import::default());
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
        // On Windows the window has one of its own.
        let closes = |cx: &mut VisualTestContext| cx.update(|window, _| window.find_all("close").len());
        let before = closes(cx);
        cx.update(|window, cx| Toast::new("made-up", Tone::Bad, "It did not work").show(window, cx));
        wait(cx);
        assert_eq!(closes(cx), before + 1);
        tab_to("close", cx);
        press("escape", cx);
        wait(cx);
        assert_eq!(closes(cx), before, "Escape closes it");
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
fn the_session_panel_is_a_column_and_a_card_beside_the_right_panel(cx: &mut TestAppContext) {
    let (shell, cx) = window("session-panel", 800., cx);
    go(Go::Session("session:a".into()), &shell, cx);
    // Where its rows begin and end.
    let stands = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let row = window.find_all("panel-device").first().map(|row| row.bounds());
            row.map(|row| (row.left().as_f32(), row.right().as_f32()))
        })
    };
    let column = stands(cx).expect("with room a column at first");
    assert!(column.0 > 1200. - 320. && column.1 < 1200., "{column:?}");
    click("toggle-changes", cx);
    assert_eq!(stands(cx), None, "not by itself beside the right panel");
    click("toggle-session-panel", cx);
    let card = stands(cx).expect("a card");
    let edge = 1200. - Layout::default().changes_width;
    assert!(card.0 > edge - 320. && card.1 < edge, "left of the right panel: {card:?}");
    press("escape", cx);
    assert_eq!(stands(cx), None);
    assert!(shell.read_with(cx, |shell, _| shell.session.is_some()), "Escape closes only the card");
    click("toggle-session-panel", cx);
    cx.simulate_resize(size(px(700.), px(800.)));
    cx.run_until_parked();
    assert!(stands(cx).is_some(), "a card over the conversation in a narrow window");
    cx.simulate_resize(size(px(1200.), px(800.)));
    cx.run_until_parked();
    click("toggle-changes", cx);
    assert_eq!(stands(cx), Some(column), "back when the right panel closes");
    click("toggle-session-panel", cx);
    click("toggle-changes", cx);
    click("toggle-changes", cx);
    assert_eq!(stands(cx), None, "hidden stays hidden");
    assert!(shell.read_with(cx, |shell, _| shell.shared.layout.get().session_panel_off), "also after a restart");
    click("toggle-session-panel", cx);
    click("panel-happened", cx);
    assert!(shell.read_with(cx, |shell, _| shell.settings.is_some()));
}

#[gpui_kit::test]
fn the_session_panel_is_that_of_the_next_agent_from_enter_on(cx: &mut TestAppContext) {
    let (shell, cx) = window("session-panel-next", 800., cx);
    go(Go::Session("session:a".into()), &shell, cx);
    let rows = |cx: &mut VisualTestContext| {
        shell.update(cx, |shell, cx| shell.session.as_ref().unwrap().update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
        ["panel-agent", "panel-context"].map(|id| label(id, cx).unwrap_or_default())
    };
    let model = Model { id: "six".into(), name: "GPT 6".into(), ..Model::default() };
    let picked = Picked { model: Some(model), effort: None };
    let another = Another { agent: Agent::Codex, picked, account: None, mode: None };
    shell.update(cx, |shell, _| shell.shared.drafts().others.insert("session:a".into(), another.clone()));
    assert!(!rows(cx)[0].contains("Codex"), "only chosen");
    shell.update(cx, |shell, _| {
        shell.shared.drafts().leave_to("session:a", another, "Go on".into(), Vec::new(), now());
    });
    assert_eq!(rows(cx), ["Codex, GPT 6", "Context window, Empty"]);
}

#[gpui_kit::test]
fn a_press_outside_closes_the_card_of_the_session_panel_and_never_the_column(cx: &mut TestAppContext) {
    let (shell, cx) = window("session-card", 800., cx);
    go(Go::Session("session:a".into()), &shell, cx);
    let shown = |cx: &mut VisualTestContext| cx.update(|window, _| !window.find_all("panel-device").is_empty());
    // In the conversation, left of the right panel.
    let outside = |cx: &mut VisualTestContext| {
        cx.simulate_click(point(px(400.), px(400.)), Modifiers::default());
        cx.run_until_parked();
    };
    outside(cx);
    assert!(shown(cx), "the column covers nothing");
    click("toggle-changes", cx);
    click("toggle-session-panel", cx);
    click("panel-device", cx);
    assert!(shown(cx), "a press inside");
    let menu = shell.read_with(cx, |shell, cx| shell.session.as_ref().unwrap().read(cx).card_menu());
    menu.set(true);
    outside(cx);
    assert!(shown(cx), "a press in a menu of the card");
    menu.set(false);
    outside(cx);
    assert!(!shown(cx), "a press outside");
    click("toggle-session-panel", cx);
    click("toggle-session-panel", cx);
    assert!(!shown(cx), "its button closes it, and does not open it again");
    click("toggle-session-panel", cx);
    go(Go::Settings(Page::General), &shell, cx);
    go(Go::Session("session:a".into()), &shell, cx);
    assert!(!shown(cx), "no card is left behind");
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
    // The last one gets the keyboard from the field: it goes up, and Enter opens it for new words.
    press("escape", cx);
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
fn the_field_for_a_wish_stays_open_below_the_last_one_and_never_scrolls_away(cx: &mut TestAppContext) {
    let (shell, cx) = window("wish-below", 600., cx);
    let shared = open_wishes(&shell, cx);
    let all = |cx: &mut VisualTestContext| shared.wishes.read_with(cx, |list, _| list.of(&in_shop("session:c")));
    let place = |id: &str, cx: &mut VisualTestContext| {
        let id = SharedString::from(id.to_string());
        cx.update(|window, _| window.find_all(id)[0].bounds())
    };
    // A card is found by its button.
    let card = |id: &str, cx: &mut VisualTestContext| place(&format!("start-{id}"), cx);
    click("add-wish", cx);
    let empty = place("save-wish", cx);
    let mut fields = Vec::new();
    for n in 1..=12 {
        cx.simulate_input(&format!("Wish {n}"));
        press("enter", cx);
        let all = all(cx);
        assert_eq!((all.len(), all[n - 1].wish.text.clone()), (n, format!("Wish {n}")), "the field is empty again");
        let (last, field) = (card(&all[n - 1].wish.id, cx), place("save-wish", cx));
        assert!(last.top() > px(0.) && last.bottom() < field.top(), "{last:?} is not above {field:?}");
        assert!(field.bottom() <= px(600.));
        fields.push(field.top());
    }
    assert!(empty.top() < fields[0] && fields[0] < fields[1], "it goes down with a short list");
    assert_eq!(fields[10], fields[11], "and stays at the bottom below a long one");
    assert!(card(&all(cx)[0].wish.id, cx).bottom() < place("pause-wishes", cx).bottom(), "the first is scrolled away");

    // One of the project stands below the new one, which is still seen whole.
    let old = Wish { id: "b".repeat(32), project: "shop".into(), text: "Old".into(), changed: 1, ..Wish::default() };
    Store::open(&shared.backend.data().join("graph.db")).unwrap().merge_wish(&old).unwrap();
    cx.simulate_input("Wish 13");
    press("enter", cx);
    let (new, old) = (card(&all(cx)[12].wish.id, cx), place(&format!("take-{}", old.id), cx));
    assert!(new.bottom() < old.top() && new.bottom() < place("save-wish", cx).top(), "{new:?}");
    assert!(new.top() > place("pause-wishes", cx).bottom(), "{new:?}");
    press("escape", cx);
    assert!(cx.update(|window, _| window.find_all("save-wish").is_empty()));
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
    tab_to("no", cx);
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

fn told(sessions: &[Arc<Session>], shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let all = Overview { sessions: sessions.to_vec(), today: "2026-01-31".into(), ..Overview::default() };
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.show(Ok(all), window, cx)));
    cx.run_until_parked();
}

fn place(id: &str, cx: &mut VisualTestContext) -> Option<Point<Pixels>> {
    let id = SharedString::from(format!("row:session:{id}"));
    cx.update(|window, _| window.find_all(id).first().map(|row| row.bounds().center()))
}

/// The rows of these sessions from the top.
fn order(cx: &mut VisualTestContext) -> String {
    let mut rows: Vec<_> = ["a", "b", "c", "d"].into_iter().filter_map(|id| Some((place(id, cx)?.y, id))).collect();
    rows.sort_by(|one, other| one.0.partial_cmp(&other.0).unwrap());
    rows.into_iter().map(|(_, id)| id).collect()
}

fn later(ms: u64, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

/// `ago` is in minutes.
fn at(id: &str, ago: i64, state: State) -> Arc<Session> {
    let session = in_shop(&format!("session:{id}"));
    Arc::new(Session { at: now() - ago * 60, state, ..(*session).clone() })
}

#[gpui_kit::test]
fn rows_hold_still_only_while_the_pointer_moves_or_presses(cx: &mut TestAppContext) {
    let (shell, cx) = window("hold", 800., cx);
    let (first, then) = (
        [at("a", 5, State::Ready), at("b", 9, State::Ready)],
        [at("a", 5, State::Ready), at("b", 1, State::Ready), at("c", 9, State::Ready)],
    );
    told(&first, &shell, cx);
    assert_eq!(order(cx), "ab");
    let b = place("b", cx).unwrap();
    cx.simulate_mouse_move(b, None, Modifiers::default());
    told(&then, &shell, cx);
    assert_eq!(order(cx), "acb", "the new one has its row at once");
    later(900, cx);
    cx.simulate_mouse_move(b + point(px(3.), px(0.)), None, Modifiers::default());
    later(900, cx);
    assert_eq!(order(cx), "acb", "it moved again");
    later(200, cx);
    assert_eq!(order(cx), "bac", "it rests there, and the order is right again");

    // Between press and release nothing moves, not even for a new one, and not when the pointer trembles.
    told(&first, &shell, cx);
    let b = place("b", cx).unwrap();
    cx.simulate_mouse_down(b, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(b + point(px(2.), px(1.)), MouseButton::Left, Modifiers::default());
    told(&then, &shell, cx);
    later(5_000, cx);
    assert_eq!(place("b", cx), Some(b));
    assert_eq!(place("c", cx), None);
    cx.simulate_mouse_up(b, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(shell.read_with(cx, |shell, cx| shell.on_screen(cx)).as_deref(), Some("session:b"), "what was pressed");
    later(1_100, cx);
    assert_eq!(order(cx), "bac");

    // It can come up beside the sidebar.
    told(&first, &shell, cx);
    cx.simulate_mouse_down(b, MouseButton::Left, Modifiers::default());
    told(&then, &shell, cx);
    assert_eq!(order(cx), "ab");
    cx.simulate_mouse_up(point(px(900.), px(400.)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(order(cx), "bac");

    // Nobody hears a button come up in another program.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    told(&first, &shell, cx);
    cx.simulate_mouse_down(b, MouseButton::Left, Modifiers::default());
    told(&then, &shell, cx);
    cx.deactivate_window();
    cx.run_until_parked();
    assert_eq!(order(cx), "bac");
}

#[gpui_kit::test]
fn left_and_right_fold_what_a_session_began(cx: &mut TestAppContext) {
    use agentmind_desktop::graph::Starter;
    let (shell, cx) = window("nested", 800., cx);
    let below = |id: &str, state: State| {
        let started_by = Some(Starter { id: "session:a".into(), title: "Cart".into() });
        Arc::new(Session { started_by, ..(*at(id, 3, state)).clone() })
    };
    let all =
        [at("a", 5, State::Ready), below("b", State::Ready), below("c", State::NeedsYou), at("d", 9, State::Ready)];
    told(&all, &shell, cx);
    assert_eq!(order(cx), "abcd");
    let sidebar = shell.read_with(cx, |shell, _| shell.sidebar.clone());
    cx.update(|window, cx| sidebar.focus_handle(cx).focus(window, cx));
    // From Board over Needs you and the project to the session.
    press("down down down left", cx);
    assert_eq!(order(cx), "ad");
    assert!(label("row:session:a", cx).unwrap().ends_with("Needs you below it"), "{:?}", label("row:session:a", cx));
    assert!(shell.read_with(cx, |shell, _| shell.shared.kept().folded.contains("session:a")));
    press("right", cx);
    assert_eq!(order(cx), "abcd");
    click("fold", cx);
    assert_eq!(order(cx), "ad");
    assert!(shell.read_with(cx, |shell, _| shell.session.is_none()), "the arrow opens nothing");
    // The one that began them is gone.
    told(&all[1..], &shell, cx);
    later(1_100, cx);
    assert_eq!(order(cx), "cbd");
    // At the project they fold it.
    told(&all, &shell, cx);
    press("up left", cx);
    assert_eq!(order(cx), "");
}

#[gpui_kit::test]
fn the_archive_button_of_the_done_ones_stands_in_their_row(cx: &mut TestAppContext) {
    use agentmind_desktop::graph::Starter;
    let (shell, cx) = window("done", 800., cx);
    let lead = Arc::new(Session { lead: Some(Default::default()), ..(*at("a", 5, State::Ready)).clone() });
    let done = |id: &str| {
        let started_by = Some(Starter { id: "session:a".into(), title: "Cart".into() });
        Arc::new(Session { started_by, ..(*at(id, 3, State::Closed)).clone() })
    };
    told(&[lead, done("b"), done("c")], &shell, cx);
    let bounds = |id: &str, cx: &mut VisualTestContext| {
        let id = SharedString::from(id.to_string());
        cx.update(|window, _| window.find_all(id).first().map(|found| found.bounds()))
    };
    let row = bounds("rest:session:a", cx).unwrap();
    assert_eq!(bounds("Archive the done ones", cx), None, "only below the pointer");
    cx.simulate_mouse_move(row.center(), None, Modifiers::default());
    let button = bounds("Archive the done ones", cx).unwrap();
    assert!(row.contains(&button.origin) && row.contains(&button.bottom_right()), "{button:?} in {row:?}");
    assert!(button.right() > row.center().x, "at its right edge");
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, _| shell.shared.kept().archived.contains_key("session:b")));
    assert_eq!((place("b", cx), bounds("rest:session:a", cx)), (None, None), "archived, not shown");
}

/// What `main` does with the menu of the app.
fn with_menu(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        menu::handle(cx);
        let (handle, all, front) = (window.window_handle(), shell.read(cx).shared.updates.clone(), shell.clone());
        let ask = move |ask: menu::Ask, cx: &mut App| {
            let front = front.clone();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| front.update(cx, |shell, cx| ask(shell, window, cx)));
            });
        };
        menu::handle_asks(all, ask, cx);
    });
}

#[gpui_kit::test]
fn opening_the_window_for_updates_takes_the_blue_dot_away_and_keeps_what_was_seen(cx: &mut TestAppContext) {
    let (shell, cx) = window("seen", 420., cx);
    with_menu(&shell, cx);
    let updates = shell.read_with(cx, |shell, _| shell.shared.updates.clone());
    updates.update(cx, |all, cx| {
        all.providers.push(ProviderUpdate {
            agent: Agent::Codex,
            from: "1.0.0".into(),
            to: "1.1.0".into(),
            state: ProviderState::Out,
            update: Rc::new(|_| {}),
        });
        cx.notify();
    });
    assert_eq!(updates.read_with(cx, |all, _| all.dot()), Some(Tone::You));
    cx.update(|window, cx| window.dispatch_action(Box::new(menu::ShowUpdates), cx));
    wait(cx);
    assert!(asked(cx));
    assert_eq!(updates.read_with(cx, |all, _| all.dot()), None);
    let seen = shell.read_with(cx, |shell, _| shell.shared.kept().seen.clone());
    assert_eq!(seen.get("codex").map(String::as_str), Some("1.1.0"));
}

#[gpui_kit::test]
fn a_look_for_updates_answers_in_a_window_that_shows_what_is_new(cx: &mut TestAppContext) {
    let (shell, cx) = window("updates", 420., cx);
    // So that a closed dialog is gone at once.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    with_menu(&shell, cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(menu::CheckForUpdates), cx));
    wait(cx);
    assert!(asked(cx) && shell.read_with(cx, |shell, _| shell.settings.is_none()));
    let inside = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let bounds = window.find_all(id)[0].bounds();
            bounds.top() >= px(16.) && bounds.bottom() <= window.viewport_size().height - px(16.)
        })
    };
    assert!(["dialog-title", "update-state", "later"].into_iter().all(|id| inside(id, cx)), "also in a low window");
    press("enter", cx);
    assert!(asked(cx), "nobody went to a button");
    tab_to("later", cx);
    press("enter", cx);
    wait(cx);
    assert!(!asked(cx) && shell.read_with(cx, |shell, _| shell.update_window.upgrade().is_none()));
}

#[gpui_kit::test]
fn a_dialog_for_content_is_at_most_560_high_and_fits_into_a_low_window(cx: &mut TestAppContext) {
    for high in [1200., 400.] {
        let (_shell, cx) = window(&format!("content-{high}"), high, cx);
        cx.update(|window, cx| {
            let scroll = ScrollHandle::new();
            window.open_dialog(cx, move |dialog, window, cx| {
                let lines = (0..100).map(|n| div().child(format!("Line {n}")));
                parts::Content {
                    title: "Made up".into(),
                    about: SharedString::default(),
                    wide: theme::QUESTION,
                    scroll: scroll.clone(),
                    body: div().flex().flex_col().children(lines).into_any_element(),
                    buttons: vec![parts::normal("last", "Close")],
                }
                .on(dialog, window, cx)
            });
        });
        wait(cx);
        cx.update(|window, _| {
            let (title, last) = (window.find_all("dialog-title")[0].bounds(), window.find_all("last")[0].bounds());
            let bottom = window.viewport_size().height - px(16.);
            assert!(
                title.top() >= px(16.) && last.bottom() <= bottom,
                "{title:?} and {last:?} in a window {high} high"
            );
            if high > 1000. {
                // The padding above the title and below the buttons, and the line of 1 px.
                let all = last.bottom() - title.top() + theme::WIDE + theme::APART + px(2.);
                assert_eq!(all, theme::DIALOG_HIGH);
            }
        });
    }
}

#[gpui_kit::test]
fn what_is_new_comes_once_after_an_update_and_over_nothing_that_the_person_does(cx: &mut TestAppContext) {
    let (shell, cx) = window("news", 800., cx);
    let news = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.show_news(window, cx)));
        wait(cx);
        asked(cx)
    };
    assert!(!news(&shell, cx), "a first installation");
    shell.read_with(cx, |shell, _| shell.shared.kept().begin(false));
    for busy in [Go::NewTask, Go::Session("session:a".into()), Go::Settings(Page::General)] {
        go(busy, &shell, cx);
        assert!(!news(&shell, cx));
    }
    go(Go::Board, &shell, cx);
    asks(1, LEADS, &shell, cx);
    press("escape", cx);
    wait(cx);
    assert!(!news(&shell, cx), "an agent still asks");
    told(&[at("a", 1, State::Ready)], &shell, cx);
    assert!(news(&shell, cx));
    press("escape", cx);
    wait(cx);
    assert!(!news(&shell, cx), "never twice");
}

#[gpui_kit::test]
fn a_question_waits_for_its_action_and_says_why_it_failed(cx: &mut TestAppContext) {
    let (_shell, cx) = window("question", 800., cx);
    // So that a closed dialog is gone at once.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (tell, told) = async_channel::unbounded::<Result<(), String>>();
    let ask = |cx: &mut VisualTestContext| {
        let told = told.clone();
        cx.update(|window, cx| {
            let act = move |_: &mut Window, cx: &mut App| {
                let told = told.clone();
                cx.spawn(async move |_| told.recv().await.unwrap())
            };
            parts::asking_to_lose("Delete this page?", "It is gone for good.", "Delete page").open(window, cx, act);
        });
        wait(cx);
    };
    ask(cx);
    let focused = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find_all(id)[0].try_focused() == Ok(Some(true)))
    };
    let count = |id: &'static str, cx: &mut VisualTestContext| cx.update(|window, _| window.find_all(id).len());
    assert!(focused("no", cx), "the keyboard begins on Cancel");
    tab_to("yes", cx);
    press("enter", cx);
    press("escape", cx);
    assert!(asked(cx), "nothing closes it while the action runs");
    tell.try_send(Err("The disk is full.".into())).unwrap();
    wait(cx);
    assert!(asked(cx) && count("failed", cx) == 1);
    tab_to("yes", cx);
    press("enter", cx);
    tell.try_send(Ok(())).unwrap();
    wait(cx);
    assert!(!asked(cx));

    // A menu of the app closed it meanwhile, so a toast says the reason.
    ask(cx);
    tab_to("yes", cx);
    press("enter", cx);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    wait(cx);
    tell.try_send(Err("The disk is full.".into())).unwrap();
    wait(cx);
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
}

/// "f6" is chosen in place of the usual ones, which then only do what the box has them for.
#[gpui_kit::test]
fn the_keys_of_send_now_send_in_a_turn_and_while_the_agent_rests(cx: &mut TestAppContext) {
    let (shell, cx) = window("send-now", 800., cx);
    let works = Arc::new(Session { joins: true, ..(*at("a", 1, State::Working)).clone() });
    told(&[works, at("b", 1, State::Ready)], &shell, cx);
    for id in ["session:a", "session:b"] {
        for keys in ["secondary-enter", "ctrl-enter", "secondary-shift-enter", "f6"] {
            let send_now =
                shortcuts::FEATURES.iter().flat_map(|(_, all)| *all).find(|one| one.name == "Send now").unwrap();
            if keys == "f6" {
                cx.update(|_, cx| shortcuts::choose(send_now, Some(&Keystroke::parse(keys).unwrap()), cx)).unwrap();
            }
            go(Go::Session(id.into()), &shell, cx);
            let text =
                |cx: &VisualTestContext| shell.read_with(cx, |shell, _| shell.shared.drafts().text(id).to_string());
            cx.simulate_input("go on");
            assert_eq!(text(cx), "go on");
            press(keys, cx);
            assert_eq!(text(cx), "", "{keys} in {id}");
            if keys != "f6" {
                continue;
            }
            cx.simulate_input("go on");
            press("secondary-shift-enter", cx);
            assert!(text(cx).trim() == "go on", "a freed key loses nothing: {:?}", text(cx));
            press("f6", cx);
            assert_eq!(text(cx), "");
            cx.update(|_, cx| shortcuts::reset(send_now, cx)).unwrap();
        }
    }
}

/// Presses the keys that the lists show, from the box where the person writes. A new row is in here by itself.
#[gpui_kit::test]
fn every_row_of_the_shortcuts_does_what_it_says(cx: &mut TestAppContext) {
    let (shell, cx) = window("rows", 800., cx);
    // Both work and take a message into their turn, or "Send now" would be nothing that a key can do.
    let works =
        |id: &str| Arc::new(Session { state: State::Working, joins: true, ..(*at(id, 1, State::Working)).clone() });
    told(&[works("a"), works("b")], &shell, cx);
    let did = Rc::new(std::cell::RefCell::new(Vec::new()));
    let told = did.clone();
    with_menu(&shell, cx);
    let _watch = cx.update(|_, cx| {
        // It is told only of what somebody has handled.
        cx.observe_keystrokes(move |event, _, _| {
            told.borrow_mut().extend(event.action.as_ref().map(|a| a.boxed_clone()))
        })
    });
    let features = shortcuts::FEATURES.into_iter().flat_map(|(_, features)| features);
    let rows = features.map(|one| (one.name, one.action, Some(one))).chain(menu::OTHERS.map(|(n, a)| (n, a, None)));
    for (name, action, feature) in rows {
        if let Some(feature) = feature.filter(|_| cx.update(|_, cx| parts::keys(action, cx).is_none())) {
            let keys = Keystroke::parse("f7").unwrap();
            cx.update(|_, cx| shortcuts::choose(feature, Some(&keys), cx)).unwrap();
        }
        // The lists show one of them, and the menus maybe another.
        let all = cx.update(|_, cx| {
            let bound = cx.key_bindings();
            let bound = bound.borrow();
            bound
                .bindings_for_action(action)
                .map(|one| one.keystrokes()[0].unparse(cx.platform_info().os))
                .collect::<Vec<_>>()
        });
        for keys in &all {
            let mut done = false;
            // The first of the two has no session before it, and the second none after it.
            for (id, other) in [("session:a", "session:b"), ("session:b", "session:a")] {
                for id in [other, id] {
                    go(Go::Session(id.into()), &shell, cx);
                }
                let before = shell.read_with(cx, |shell, _| shell.shared.layout.get().sidebar_open);
                did.borrow_mut().clear();
                press(keys, cx);
                let handled = did.borrow_mut().pop();
                if let Some(handled) = &handled {
                    assert!(handled.partial_eq(action), "{keys} for “{name}” does {}", handled.name());
                    done = true;
                }
                cx.update(|window, cx| {
                    let dialog = window.has_active_dialog(cx);
                    let full = window.is_fullscreen();
                    shell.update(cx, |shell, cx| {
                        let page = shell.on_screen(cx);
                        let does = match name {
                            "New task" => shell.writing,
                            "Search" | "These shortcuts" => dialog,
                            "Board" | "Back" => page.is_none() && shell.session.is_none(),
                            "Settings" => shell.settings.is_some(),
                            "Show or hide the sidebar" => shell.shared.layout.get().sidebar_open != before,
                            "Previous session" | "Next session" => handled.is_none() || page.as_deref() == Some(other),
                            "Previous tab" | "Next tab" | "Close the tab" => page.as_deref() == Some(other),
                            "Show or hide the right panel" | "Maximize or restore the right panel" | "Changes" => {
                                shell.with_panel().is_some_and(|page| page.read(cx).changes_seen(window))
                            }
                            "Full screen" => full,
                            _ => true,
                        };
                        assert!(does, "“{name}” from {id}");
                    });
                    window.close_all_dialogs(cx);
                    if full {
                        window.toggle_fullscreen();
                    }
                    let mut layout = shell.read(cx).shared.layout.get();
                    (layout.sidebar_open, layout.panel_open) = (true, false);
                    shell.read(cx).shared.layout.set(layout);
                });
                wait(cx);
            }
            assert!(done, "nobody does “{name}” for {keys}");
        }
    }
}

#[gpui_kit::test]
fn a_session_moves_to_another_project_with_undo_and_back(cx: &mut TestAppContext) {
    let (shell, cx) = window("move", 800., cx);
    let blog = Arc::new(Session { project: "blog".into(), ..(*in_shop("session:d")).clone() });
    told(&[in_shop("session:c"), blog], &shell, cx);
    go(Go::Session("session:c".into()), &shell, cx);
    let to = |project: &str, cx: &mut VisualTestContext| {
        let asked = crate::ui::session_menu::Asked {
            id: "session:c".into(),
            what: crate::ui::session_menu::What::Move,
            at: Some(project.into()),
        };
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.asked(&asked, window, cx)));
        cx.run_until_parked();
    };
    let shown = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let listed = shell.sessions.iter().find(|s| s.id == "session:c").unwrap().project.clone();
            let page = shell.session.as_ref().map(|page| page.read(cx).session().project.clone());
            (listed, page)
        })
    };
    let blog = || ("blog".to_string(), Some("blog".to_string()));
    to("blog", cx);
    assert_eq!(shown(cx), blog(), "its page stays open");
    // The toast slides in first.
    later(500, cx);
    click("act", cx);
    assert_eq!(shown(cx), ("shop".to_string(), Some("shop".to_string())), "Undo");
    to("blog", cx);
    assert_eq!(shown(cx), blog());
    let names = shell.update(cx, |shell, cx| {
        let session = shell.sessions.iter().find(|s| s.id == "session:c").unwrap().clone();
        let rows = crate::ui::session_menu::rows(&shell.sidebar, &session, &shell.shared, cx);
        let moving = rows.iter().filter_map(Row::item).find(|item| item.name == "Move to project").unwrap().clone();
        let name = |item: &Item| format!("{}{}", item.name, if item.now { " ✓" } else { "" });
        moving.beside.iter().filter_map(Row::item).map(name).collect::<Vec<_>>()
    });
    assert_eq!(names, ["Back to shop", "blog ✓", "shop", "No project"]);
    to("shop", cx);
    assert_eq!(shown(cx).0, "shop", "back to its own");
    assert!(shell.read_with(cx, |shell, _| shell.shared.kept().projects.is_empty()));
}

#[gpui_kit::test]
fn tabs_of_sessions_that_an_agent_put_away_close_except_the_one_on_screen(cx: &mut TestAppContext) {
    let (shell, cx) = window("put-away", 800., cx);
    go(Go::Session("session:a".into()), &shell, cx);
    go(Go::Session("session:b".into()), &shell, cx);
    let tabs = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell.tabs.iter().map(|tab| tab.read(cx).session().id.clone()).collect::<Vec<_>>()
        })
    };
    assert_eq!(tabs(cx), ["session:a", "session:b"]);
    let sort = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.sort(false, window, cx)));
        cx.run_until_parked();
    };
    shell.update(cx, |shell, _| {
        let mut kept = shell.shared.kept();
        for id in ["session:a", "session:b"] {
            kept.archived.insert(id.into(), now() + 3600);
        }
    });
    sort(cx);
    assert_eq!(tabs(cx), ["session:b"]);
    go(Go::Board, &shell, cx);
    sort(cx);
    assert!(tabs(cx).is_empty(), "it closes once the person left it");
}

fn ids(all: &[&str]) -> Vec<String> {
    all.iter().map(|id| id.to_string()).collect()
}

fn on_screen(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |shell, cx| shell.session.as_ref().map(|view| view.read(cx).session().id.clone()))
}

#[gpui_kit::test]
fn the_window_opens_where_it_was_left_and_reads_only_the_page_in_front(cx: &mut TestAppContext) {
    let left = WhereLeft {
        tabs: ids(&["session:a", "session:deleted", "session:b"]),
        front: Front::Session("session:b".into(), 1),
    };
    // Changes and Commits are open.
    let layout = Layout { tabs: std::array::from_fn(|ix| ix < 2), ..Layout::default() };
    let (shell, cx) = window_left("left", 800., (left, layout), cx);
    let now = |cx: &mut VisualTestContext| {
        shell.update(cx, |shell, cx| {
            shell.keep_left(cx);
            let unopened = shell.unopened.iter().map(|tab| tab.read(cx).session().id.clone()).collect::<Vec<_>>();
            (shell.shared.left.borrow().clone(), unopened)
        })
    };
    let kept = WhereLeft { tabs: ids(&["session:a", "session:b"]), front: Front::Session("session:b".into(), 1) };
    assert_eq!(now(cx), (kept, ids(&["session:a"])), "Commits in front, and the other tab not read");
    go(Go::Session("session:a".into()), &shell, cx);
    assert!(now(cx).1.is_empty(), "read once it is in front");
    go(Go::NewTask, &shell, cx);
    assert_eq!(now(cx).0.front, Front::Task);
}

#[gpui_kit::test]
fn the_next_tab_takes_the_place_of_one_that_is_gone(cx: &mut TestAppContext) {
    let gone = Front::Session("session:deleted".into(), 0);
    let left = WhereLeft { tabs: ids(&["session:a", "session:deleted"]), front: gone };
    let (shell, cx) = window_left("left-gone", 800., (left, Layout::default()), cx);
    assert_eq!(on_screen(&shell, cx).as_deref(), Some("session:a"));
}

#[gpui_kit::test]
fn the_board_takes_the_place_of_tabs_that_are_all_gone(cx: &mut TestAppContext) {
    let left = WhereLeft { tabs: ids(&["session:deleted"]), front: Front::Session("session:deleted".into(), 0) };
    let (shell, cx) = window_left("left-board", 800., (left, Layout::default()), cx);
    assert!(on_screen(&shell, cx).is_none() && shell.read_with(cx, |shell, _| shell.tabs.is_empty()));
}

fn importing(agents: Vec<(Agent, bool)>, reading: bool) -> agentmind_desktop::import::Import {
    use agentmind_desktop::import::{Ask, Found, Import, Imported};
    let found =
        |here: bool| here.then(|| Found { sessions: Some(2500), folder: "/made-up/a/long/folder/of/an/agent".into() });
    let agents =
        agents.into_iter().map(|(agent, here)| Imported { agent, sessions: 0, at: None, on: None, found: found(here) });
    Import { ask: Some(Ask::First), agents: agents.collect(), reading, ..Import::default() }
}

#[gpui_kit::test]
fn the_import_is_asked_once_only_for_the_agents_found_and_escape_is_not_now(cx: &mut TestAppContext) {
    let (shell, cx) = window("import", 800., cx);
    let import = importing(vec![(Agent::Claude, true), (Agent::Codex, false)], false);
    let held = |cx: &mut VisualTestContext| cx.update(|_, cx| shell.read(cx).shared.held.get());
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.shared.held.set(true); // As at a start.
            shell.shared.kept().news = "0.0.1".into(); // What is new waits too.
            shell.import = Some(import.clone());
            shell.ask_import(window, cx);
            shell.show_news(window, cx);
        })
    });
    wait(cx);
    assert!(asked(cx));
    assert_eq!(label("yes", cx).as_deref(), Some("Import from Claude Code"), "Codex is not here");
    assert!(held(cx), "no program of an agent starts before the answer");
    let (switch, dialog) = cx.update(|window, _| {
        let switch = window.find_all(("import-agent", 0usize)).first().map(|found| found.bounds());
        // The buttons end where the dialog does, less its padding.
        (switch, window.find_all("yes")[0].bounds())
    });
    let switch = switch.expect("the switch of Claude Code is drawn");
    assert!(
        switch.right() <= dialog.right() && switch.size.width > px(0.),
        "a long folder gives way: {switch:?} {dialog:?}"
    );
    press("escape", cx);
    wait(cx);
    assert!(!held(cx), "they start after it, without a restart");
    assert!(cx.update(|_, cx| shell.read(cx).update_window.upgrade().is_some()), "What is new comes at once after it");
    cx.update(|window, cx| window.close_dialog(cx));
    wait(cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.ask_import(window, cx)));
    assert!(!asked(cx), "once");
}

#[gpui_kit::test]
fn programs_wait_for_the_question_unless_the_person_opens_new_task_or_no_agent_is_here(cx: &mut TestAppContext) {
    let (shell, cx) = window("import-held", 800., cx);
    let (held, waits) = (
        |shell: &Entity<Shell>, cx: &mut VisualTestContext| cx.update(|_, cx| shell.read(cx).shared.held.get()),
        |shell: &Entity<Shell>, cx: &mut VisualTestContext| cx.update(|_, cx| shell.read(cx).import_waits(false)),
    );
    cx.update(|_, cx| {
        shell.update(cx, |shell, _| {
            shell.shared.held.set(true);
            shell.import = None;
        })
    });
    assert!(waits(&shell, cx), "nobody knows yet whether a question comes");
    go(Go::NewTask, &shell, cx);
    assert!(!held(&shell, cx), "a click of the person");

    let nobody = importing(vec![(Agent::Claude, false)], false);
    cx.update(|_, cx| shell.update(cx, |shell, _| shell.import = Some(nobody)));
    assert!(!waits(&shell, cx), "no agent is here, so none comes and What is new does not wait for ever");
}

#[gpui_kit::test]
fn a_task_that_starts_shows_its_message_where_the_page_of_its_session_will(cx: &mut TestAppContext) {
    let (shell, cx) = window("starts", 800., cx);
    let before = Overview { sessions: vec![in_shop("session:c")], today: "2026-01-31".into(), ..Overview::default() };
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.show(Ok(before), window, cx)));
    let (text, at) = ("Fix the cart", now());
    let seen = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let said = window.find_all("said");
            let said = said.iter().filter(|said| said.label().is_some_and(|label| label.starts_with("You, ")));
            let said = said.map(|said| (said.label().unwrap().to_string(), said.bounds())).collect::<Vec<_>>();
            let working = window.find_all("doing").iter().map(|line| line.bounds().top()).collect::<Vec<_>>();
            (said, working, window.find_all("prompt").iter().map(|found| found.bounds()).collect::<Vec<_>>())
        })
    };
    go(Go::NewTask, &shell, cx);
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| shell.task.update(cx, |task, cx| task.starts_made_up(text, at, cx)))
    });
    cx.run_until_parked();
    let starting = seen(cx);
    assert!(starting.0.len() == 1 && starting.1.len() == 1 && starting.2.len() == 1, "{starting:?}");

    let started = Arc::new(Session { state: State::Working, ..(*in_shop("session:e")).clone() });
    shell.update(cx, |shell, _| shell.shared.drafts().began("session:e", text.into(), Vec::new(), at));
    let sessions = vec![in_shop("session:c"), started];
    let overview = Overview { sessions, today: "2026-01-31".into(), ..Overview::default() };
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.task.update(cx, |task, cx| task.finish(None, window, cx));
            shell.show(Ok(overview), window, cx);
        })
    });
    go(Go::Session("session:e".into()), &shell, cx);
    assert_eq!(seen(cx), starting, "the message, Working and the box stand still");
}

#[gpui_kit::test]
fn the_page_keeps_its_height_before_during_and_after_a_turn(cx: &mut TestAppContext) {
    let (shell, cx) = window("steady", 800., cx);
    let box_at = |state, cx: &mut VisualTestContext| {
        let sessions = vec![Arc::new(Session { state, ..(*in_shop("session:c")).clone() })];
        let overview = Overview { sessions, today: "2026-01-31".into(), ..Overview::default() };
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.show(Ok(overview), window, cx)));
        go(Go::Session("session:c".into()), &shell, cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("prompt").iter().map(|found| found.bounds()).collect::<Vec<_>>()
        })
    };
    let before = box_at(State::Ready, cx);
    assert_eq!(before.len(), 1);
    assert_eq!(box_at(State::Working, cx), before, "the status bar neither comes nor goes with a turn");
    assert_eq!(box_at(State::Ready, cx), before);
}

#[gpui_kit::test]
fn a_session_works_from_enter_on_until_the_turn_of_that_message_ends(cx: &mut TestAppContext) {
    let (shell, cx) = window("turns", 800., cx);
    let account = || Another { agent: Agent::Claude, picked: Picked::default(), account: Some("b".into()), mode: None };
    let leave = |cx: &mut VisualTestContext| {
        shell.update_in(cx, |shell, window, cx| {
            let id = shell.shared.drafts().leave_to("session:a", account(), "Go on".into(), Vec::new(), now());
            shell.show_turns(window, cx);
            id
        })
    };
    // What all lists say, and whether it has the dot.
    let says = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let state = shell.shared.sessions.borrow().iter().find(|s| s.id == "session:a").unwrap().state;
            (state, shell.shared.kept().unread.contains("session:a"))
        })
    };
    let engine = |state: State, cx: &mut VisualTestContext| {
        told(&[at("a", 0, state)], &shell, cx);
        says(cx)
    };
    assert_eq!(engine(State::Closed, cx), (State::Closed, false));
    leave(cx);
    assert_eq!(says(cx), (State::Working, false), "at once");
    for state in [State::Closed, State::Starting, State::Ready] {
        assert_eq!(engine(state, cx), (State::Working, false), "{state:?}");
    }
    shell.update(cx, |shell, _| shell.shared.drafts().move_to("session:a", "session:a"));
    assert_eq!(engine(State::Ready, cx), (State::Working, false), "open, and its turn has not begun");
    assert!(shell.read_with(cx, |shell, _| shell.shared.drafts().begins("session:a")));
    assert_eq!(engine(State::Working, cx), (State::Working, false));
    assert!(shell.read_with(cx, |shell, _| !shell.shared.drafts().begins("session:a")));
    assert_eq!(engine(State::Ready, cx), (State::Ready, true), "done, out of sight");

    let id = leave(cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.shared.drafts().did_not_start("session:a", id, "No.".into());
        shell.show_turns(window, cx);
    });
    assert_eq!(says(cx).0, State::Ready, "as before, when it did not start");
}

#[gpui_kit::test]
fn a_closed_menu_of_new_task_gives_the_keyboard_to_its_box(cx: &mut TestAppContext) {
    let (shell, cx) = window("task-menus", 800., cx);
    go(Go::NewTask, &shell, cx);
    let on = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
    shell.update_in(cx, |shell, window, cx| shell.task.update(cx, |task, cx| task.focus(window, cx)));
    let its_box = on(cx);
    // One without a field, and one with it.
    for menu in ["Agent", "Project"] {
        let button = cx.update(|window, _| window.find_all(menu).first().map(|button| button.bounds().center()));
        cx.simulate_click(button.unwrap_or_else(|| panic!("no {menu}")), Modifiers::default());
        cx.run_until_parked();
        assert!(on(cx) != its_box, "{menu} is open");
        press("escape", cx);
        assert!(on(cx) == its_box, "{menu}");
    }
}

#[gpui_kit::test]
fn needs_you_stands_in_the_sidebar_while_a_session_asks_and_while_its_page_is_open(cx: &mut TestAppContext) {
    let (shell, cx) = window("needs-you", 800., cx);
    told(&[at("a", 5, State::Ready)], &shell, cx);
    assert_eq!(label("Needs you", cx), None);
    told(&[at("a", 5, State::NeedsYou), at("b", 9, State::Ready)], &shell, cx);
    assert_eq!(label("Needs you", cx).as_deref(), Some("Needs you, 1"), "the number of the board's column");
    go(Go::NeedsYou, &shell, cx);
    told(&[at("a", 5, State::Ready), at("b", 9, State::Ready)], &shell, cx);
    assert_eq!(label("Needs you", cx).as_deref(), Some("Needs you"), "the page stays, with its row");
    go(Go::Board, &shell, cx);
    assert_eq!(label("Needs you", cx), None);
}

#[gpui_kit::test]
fn a_new_device_is_asked_once_and_nothing_is_shared_before_the_click(cx: &mut TestAppContext) {
    use agentmind_engine::Shared as Shares;
    let (shell, cx) = window("share", 800., cx);
    let root = std::env::temp_dir().join(format!("agentmind-keys-share-{}", std::process::id()));
    let graph = Store::open(&agentmind_engine::Folders { data: root, ..Default::default() }.graph()).unwrap();
    graph
        .conn
        .execute_batch(
            "INSERT INTO node(id, kind, label, body, at) VALUES ('project:host/shop', 'project', 'host/shop', '', '2026-01-01'),
               ('session:s1', 'session', 'Cart', '', '2026-01-01');
             INSERT INTO edge(src, rel, dst, at) VALUES ('session:s1', 'in', 'project:host/shop', '2026-01-01');",
        )
        .unwrap();
    let backend = cx.update(|_, cx| shell.read(cx).shared.backend.clone());
    let open = |first: bool, cx: &mut VisualTestContext| {
        let device = ("ben".to_string(), "Ben's PC".to_string());
        cx.update(|window, cx| {
            let shared = shell.read(cx).shared.clone();
            crate::ui::share::choose(&shared, device, first, window, cx, Rc::new(|_, _| {}));
        });
        wait(cx);
    };
    open(true, cx);
    assert!(asked(cx));
    assert_eq!(label("yes", cx).as_deref(), Some("Share"), "dimmed while nothing is chosen");
    assert_eq!(label("share-only", cx).as_deref(), Some("Only these projects"), "for a screen reader");
    assert!(
        label("share-all", cx).is_some_and(|all| all.starts_with("Everything on this ")),
        "{:?}",
        label("share-all", cx)
    );
    tab_to("share-project:host/shop", cx);
    press("space", cx);
    assert_eq!(label("yes", cx).as_deref(), Some("Share 1 project"), "space checks it");
    click("share-all", cx);
    assert_eq!(label("yes", cx).as_deref(), Some("Share everything"));
    assert_eq!(backend.sharing("ben").unwrap(), None, "nothing is shared before the click");
    press("escape", cx);
    wait(cx);
    assert!(!asked(cx));
    assert_eq!(backend.sharing("ben").unwrap(), Some(Shares::nothing()), "who closes it has shared nothing");
    open(true, cx);
    assert!(!asked(cx), "once for each device");

    backend.share("ben", &Shares::Projects(["project:host/shop".to_string()].into())).unwrap();
    open(false, cx);
    assert_eq!(label("yes", cx).as_deref(), Some("Share 1 project"), "the present choice is read back");
    click("share-all", cx);
    click("yes", cx);
    wait(cx);
    assert!(!asked(cx));
    assert_eq!(backend.sharing("ben").unwrap(), Some(Shares::Everything));
}

#[gpui_kit::test]
fn the_tasks_of_the_session_panel_have_one_row_for_each_session(cx: &mut TestAppContext) {
    use agentmind_desktop::app::{Exchange, Party, Said};
    let (shell, cx) = window("panel-tasks", 800., cx);
    go(Go::Session("session:a".into()), &shell, cx);
    let party = |id: &str| Party { session: id.into(), title: "Made up".into(), ..Party::default() };
    let said =
        Said { id: 1, first: true, words: "Made-up work".into(), at: 0, state: "Read", end: false, queued: false };
    let one = |id: &str, state: &str, last_at: i64| Exchange {
        id: id.into(),
        key: id.into(),
        question: false,
        began: party("session:a"),
        other: party("session:b"),
        state: state.into(),
        why: String::new(),
        open: true,
        closed: false,
        began_at: 0,
        last_at,
        said: vec![Said { words: format!("Words of {id}"), ..said.clone() }],
        done: None,
    };
    let at = now() - 600;
    let all = vec![one("tell:1", "Answered", at - 30), one("tell:2", "Failed", at - 20), one("tell:3", "Answered", at)];
    let session = shell.read_with(cx, |shell, _| shell.session.clone().unwrap());
    session.update(cx, |view, cx| {
        view.talks().update(cx, |talks, _| talks.take(Ok(all), Ok(None)));
        cx.notify();
    });
    cx.run_until_parked();
    let rows = cx.update(|window, _| {
        ["panel-task-tell:1", "panel-task-tell:2", "panel-task-tell:3"].map(|id| window.find_all(id).len())
    });
    assert_eq!(rows, [0, 0, 1]);
    assert_eq!(label("panel-task-tell:3", cx).as_deref(), Some("Coupon, 3 messages, Words of tell:3, Done · 10 min"));
    click("panel-task-tell:3", cx);
    assert_eq!(
        shell.read_with(cx, |shell, cx| shell.session.as_ref().unwrap().read(cx).session().id.clone()),
        "session:b"
    );
}

#[gpui_kit::test]
fn a_toast_stands_above_the_status_bar_with_the_gap_that_it_has_to_the_side(cx: &mut TestAppContext) {
    let (shell, cx) = window("toast-bar", 800., cx);
    // A page without a prompt box, which would lift it higher.
    go(Go::Board, &shell, cx);
    cx.update(|window, cx| Toast::new("made-up", Tone::Bad, "It did not work").show(window, cx));
    wait(cx);
    // Its bottom, and the gaps below it and beside it.
    let stands = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let toast = window.find_all("toast")[0].bounds();
            (800. - toast.bottom().as_f32(), 1200. - toast.right().as_f32())
        })
    };
    let bar = shell.read_with(cx, |shell, cx| shell.status.read(cx).says());
    assert!(bar && shell.read_with(cx, |shell, _| shell.shared.layout.get().status_bar));
    let (below, side) = stands(cx);
    assert_eq!(below - theme::STATUS_BAR.as_f32(), side);
    shell.update(cx, |shell, cx| shell.toggle_status(cx));
    wait(cx);
    assert_eq!(stands(cx), (side, side), "down again without the bar");
}
