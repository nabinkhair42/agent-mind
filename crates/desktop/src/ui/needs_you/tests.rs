use super::*;
use crate::ui::composer::Went;
use agentmind_desktop::graph::{Answer, Kind, Permission, State};
use gpui_kit::test::TestWindowExt as _;
// The kit has a `test` of its own.
use core::prelude::v1::test;

fn asking(id: &str, minutes_ago: i64) -> Arc<Session> {
    let at = now() - minutes_ago * 60;
    let (id, title) = (format!("session:{id}"), format!("Made-up task {id}"));
    Arc::new(Session { id, title, project: "shop".into(), at, state: State::NeedsYou, ..Default::default() })
}

fn command(id: &str, open: bool) -> Permission {
    Permission {
        id: id.into(),
        open,
        lasting: Some("Bash(npm test)".into()),
        question: false,
        kind: Kind::Ran,
        about: "npm test".into(),
        text: "npm test".into(),
        asks: Vec::new(),
        reads: Vec::new(),
    }
}

/// Stands for the shell around the page: Escape goes back to the board there.
struct Shell {
    page: Entity<NeedsYou>,
    backs: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let backs = self.backs.clone();
        div()
            .key_context("Shell")
            .size_full()
            .on_action(move |_: &crate::ui::Back, _, _| backs.set(backs.get() + 1))
            .child(self.page.clone())
    }
}

/// In a window as the real one: the kit's root and the whole keymap, whose Tab and Escape come before a key listener.
fn open<'a>(
    name: &str,
    sessions: &[Arc<Session>],
    cx: &'a mut TestAppContext,
) -> (Entity<NeedsYou>, std::rc::Rc<std::cell::Cell<usize>>, &'a mut VisualTestContext) {
    let data = std::env::temp_dir().join(format!("agentmind-needs-{name}-{}", std::process::id()));
    let shared = Shared::made_up(data, cx);
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
        crate::ui::bind_keys(Default::default(), cx);
    });
    let (mut made, backs) = (None, std::rc::Rc::default());
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| NeedsYou::new(shared, cx));
        made = Some(page.clone());
        let shell = cx.new(|_| Shell { page, backs: std::rc::Rc::clone(&backs) });
        gpui_kit::component::Root::new(shell, window, cx)
    });
    cx.simulate_resize(size(px(900.), px(2400.)));
    // Only an active window hears where the keyboard goes.
    cx.update(|window, _| window.activate_window());
    let page = made.unwrap();
    page.update_in(cx, |page, window, cx| {
        page.show(sessions, window, cx);
        page.watch(true, window, cx);
        page.focus.focus(window, cx);
    });
    cx.run_until_parked();
    (page, backs, cx)
}

fn page<'a>(name: &str, cx: &'a mut TestAppContext) -> (Entity<NeedsYou>, &'a mut VisualTestContext) {
    let (page, _, cx) = open(name, &[asking("a", 1), asking("b", 5)], cx);
    (page, cx)
}

fn press(key: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.press(key, cx));
    cx.run_until_parked();
}

fn chosen(page: &Entity<NeedsYou>, cx: &mut VisualTestContext) -> Option<String> {
    page.read_with(cx, |page, _| page.chosen().map(str::to_string))
}

/// The card whose part has the keyboard.
fn keyboard_in(page: &Entity<NeedsYou>, cx: &mut VisualTestContext) -> Option<String> {
    let shown = page.read_with(cx, |page, _| page.shown().to_vec());
    shown.into_iter().find(|id| {
        let question = page.read_with(cx, |page, _| page.question(id));
        cx.update(|window, cx| {
            let choices = question.read(cx).asking().is_some_and(|asking| asking.read(cx).has_keyboard(window, cx));
            let scoped = window.within(ElementId::Name(id.clone().into()));
            choices || scoped.elements().iter().any(|one| one.try_focused() == Ok(Some(true)))
        })
    })
}

fn asks(page: &Entity<NeedsYou>, id: &str, asked: Option<Permission>, cx: &mut VisualTestContext) {
    let question = page.read_with(cx, |page, _| page.question(&format!("session:{id}")));
    question.update(cx, |question, cx| question.asks(asked, false, cx));
    cx.run_until_parked();
}

fn sent(page: &Entity<NeedsYou>, id: &str, cx: &mut VisualTestContext) -> Vec<(String, Answer)> {
    let question = page.read_with(cx, |page, _| page.question(&format!("session:{id}")));
    question.read_with(cx, |question, _| question.sent.clone())
}

fn enter(cx: &mut VisualTestContext) {
    press("enter", cx);
}

/// The time to see a card passes on the clock of the computer.
fn look(cx: &mut VisualTestContext) {
    std::thread::sleep(SEE);
    cx.executor().advance_clock(SEE);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn enter_answers_only_what_was_seen_and_never_for_the_whole_session(cx: &mut TestAppContext) {
    let (page, cx) = page("enter", cx);
    asks(&page, "a", Some(command("p1", true)), cx);
    asks(&page, "b", Some(command("p2", true)), cx);
    assert_eq!(page.read_with(cx, |page, _| page.chosen().map(str::to_string)).as_deref(), Some("session:a"));
    enter(cx);
    assert!(sent(&page, "a", cx).is_empty(), "the page has just come");

    look(cx);
    // Another command in the same session.
    asks(&page, "a", Some(command("p3", true)), cx);
    enter(cx);
    assert!(sent(&page, "a", cx).is_empty(), "the new command was not seen yet");

    look(cx);
    enter(cx);
    assert_eq!(sent(&page, "a", cx), [("p3".to_string(), Answer::Allow)], "never Allow for this session");
    assert!(sent(&page, "b", cx).is_empty());
}

#[gpui_kit::test]
fn a_card_that_comes_never_takes_the_keyboard_and_an_answered_one_goes(cx: &mut TestAppContext) {
    let (page, cx) = page("comes", cx);
    asks(&page, "a", Some(command("p1", true)), cx);
    asks(&page, "b", Some(command("p2", true)), cx);
    look(cx);
    page.update_in(cx, |page, window, cx| {
        page.show(&[asking("new", 0), asking("a", 1), asking("b", 5)], window, cx);
    });
    cx.run_until_parked();
    let chosen = |cx: &mut VisualTestContext| page.read_with(cx, |page, _| page.chosen().map(str::to_string));
    assert_eq!(chosen(cx).as_deref(), Some("session:a"), "the newest stands on top and is not chosen");

    // The agent has the answer: the card goes, and the next one that was there is chosen and waits.
    let question = page.read_with(cx, |page, _| page.question("session:a"));
    question.update(cx, |_, cx| cx.emit(Went::Answered("p1".into())));
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |page, _| page.shown().to_vec()), ["session:new", "session:b"]);
    assert_eq!(chosen(cx).as_deref(), Some("session:b"));
    enter(cx);
    assert!(sent(&page, "b", cx).is_empty(), "it became chosen by itself");
    look(cx);
    enter(cx);
    assert_eq!(sent(&page, "b", cx), [("p2".to_string(), Answer::Allow)]);

    // The last one: the page stays with one quiet line.
    page.update_in(cx, |page, window, cx| page.show(&[], window, cx));
    cx.run_until_parked();
    cx.update(|window, _| assert_eq!(window.find_all("nothing").len(), 1));
}

#[gpui_kit::test]
fn a_card_that_cannot_be_answered_here_says_why_and_opens_the_session(cx: &mut TestAppContext) {
    let (page, cx) = page("why", cx);
    // An agent that takes no answer from AgentMind.
    asks(&page, "a", Some(command("p1", false)), cx);
    cx.update(|window, _| {
        assert_eq!(window.find_all("allow").len(), 0);
        assert_eq!(window.find_all("open").len(), 2, "and the one whose question is not known yet");
        assert_eq!(window.find_all("why").len(), 2);
    });
    let opened = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = opened.clone();
    cx.update(|_, cx| cx.subscribe(&page, move |_, _: &OpenSession, _| count.set(count.get() + 1)).detach());
    look(cx);
    enter(cx);
    assert_eq!((opened.get(), sent(&page, "a", cx).len()), (1, 0));
}

fn plan(id: &str) -> Permission {
    use agentmind_desktop::graph::{AskedQuestion, Choice};
    let choices = ["Go on", "Keep planning"].map(|name| Choice { name: name.into(), ..Choice::default() }).to_vec();
    let one = AskedQuestion { choices, own: true, ..AskedQuestion::default() };
    Permission { question: true, open: true, asks: vec![one], ..command(id, true) }
}

fn question(id: &str) -> Permission {
    use agentmind_desktop::graph::{AskedQuestion, Choice};
    let choices = ["14 days", "30 days"].map(|name| Choice { name: name.into(), ..Choice::default() }).to_vec();
    let one = AskedQuestion { text: "How many days?".into(), choices, own: true, ..AskedQuestion::default() };
    Permission { question: true, open: true, asks: vec![one], ..command(id, true) }
}

/// As seen in the window: a command, a plan, a question, and one that cannot be answered here.
fn four<'a>(
    name: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<NeedsYou>, std::rc::Rc<std::cell::Cell<usize>>, &'a mut VisualTestContext) {
    let sessions = [asking("a", 1), asking("b", 2), asking("c", 3), asking("d", 4)];
    let (page, backs, cx) = open(name, &sessions, cx);
    asks(&page, "a", Some(command("p1", true)), cx);
    asks(&page, "b", Some(plan("p2")), cx);
    asks(&page, "c", Some(question("p3")), cx);
    asks(&page, "d", Some(command("p4", false)), cx);
    look(cx);
    (page, backs, cx)
}

#[gpui_kit::test]
fn tab_and_enter_answer_the_card_with_the_ring_and_never_the_first(cx: &mut TestAppContext) {
    let (page, backs, cx) = four("ring", cx);
    press("down", cx);
    assert_eq!(chosen(&page, cx).as_deref(), Some("session:b"));
    press("tab", cx);
    assert_eq!(keyboard_in(&page, cx).as_deref(), Some("session:b"), "the plan's choices, not the first card");
    press("enter", cx);
    assert!(sent(&page, "a", cx).is_empty(), "the command of another session");
    assert_eq!(sent(&page, "b", cx).iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["p2"]);

    // Escape leads from a card back to the cards, not to the board.
    press("escape", cx);
    assert_eq!((keyboard_in(&page, cx), backs.get()), (None, 0));
    assert!(cx.update(|window, cx| page.read(cx).focus.is_focused(window)));
}

#[gpui_kit::test]
fn tab_on_arrival_reaches_the_first_button_and_a_click_takes_the_keyboard_along(cx: &mut TestAppContext) {
    let (page, _, cx) = four("arrival", cx);
    press("tab", cx);
    cx.update(|window, _| {
        let deny = window.within(ElementId::Name("session:a".into())).find("deny");
        assert_eq!(deny.try_focused(), Ok(Some(true)));
    });
    // A click on another card takes the keyboard out of this one.
    cx.update(|window, cx| window.within(ElementId::Name("session:d".into())).click("why", cx));
    cx.run_until_parked();
    assert_eq!((chosen(&page, cx).as_deref(), keyboard_in(&page, cx)), (Some("session:d"), None));
    enter(cx);
    assert!(sent(&page, "a", cx).is_empty());
}

#[gpui_kit::test]
fn the_ring_goes_along_with_the_keyboard_through_all_cards(cx: &mut TestAppContext) {
    let (page, _, cx) = four("along", cx);
    let mut seen = Vec::new();
    for _ in 0..30 {
        press("tab", cx);
        let Some(within) = keyboard_in(&page, cx) else { continue };
        assert_eq!(Some(&within), chosen(&page, cx).as_ref(), "the keyboard is in a card without the ring");
        if seen.last() != Some(&within) {
            seen.push(within);
        }
    }
    assert!(seen.len() >= 4, "Tab came through {seen:?}");
    // Back again with Shift+Tab.
    for _ in 0..10 {
        press("shift-tab", cx);
        if let Some(within) = keyboard_in(&page, cx) {
            assert_eq!(Some(&within), chosen(&page, cx).as_ref(), "the keyboard is in a card without the ring");
        }
    }
}

#[gpui_kit::test]
fn tab_goes_into_the_chosen_card_and_escape_back_to_the_cards(cx: &mut TestAppContext) {
    use agentmind_desktop::graph::{AskedQuestion, Choice};
    let (page, cx) = page("tab", cx);
    let choices = ["14 days", "30 days"].map(|name| Choice { name: name.into(), ..Choice::default() }).to_vec();
    let one = AskedQuestion { text: "How many days?".into(), choices, own: true, ..AskedQuestion::default() };
    let question = Permission { question: true, open: false, asks: vec![one], ..command("q1", false) };
    asks(&page, "a", Some(command("p1", true)), cx);
    asks(&page, "b", Some(question), cx);
    let on_page = |cx: &mut VisualTestContext| cx.update(|window, cx| page.read(cx).focus.is_focused(window));
    let in_choices = |cx: &mut VisualTestContext| {
        let question = page.read_with(cx, |page, _| page.question("session:b"));
        cx.update(|window, cx| question.read(cx).asking().unwrap().read(cx).has_keyboard(window, cx))
    };
    press("down", cx);
    press("tab", cx);
    assert!(in_choices(cx), "the chosen card's choices, not the first card of the page");
    press("escape", cx);
    assert!(on_page(cx), "back to the cards, and still on the page");
    press("up", cx);
    press("tab", cx);
    cx.update(|window, _| assert_eq!(window.find_all("deny")[0].try_focused(), Ok(Some(true))));
    press("escape", cx);
    assert!(on_page(cx));
}
