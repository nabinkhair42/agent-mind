use super::*;
use gpui_kit::component::input::Textarea;
// The kit has a `test` of its own.
use core::prelude::v1::test;

struct Page {
    chooser: Entity<Chooser>,
    text: Entity<TextareaState>,
    sent: usize,
    _watch: Subscription,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        with_list(&self.chooser, div().child(Textarea::new(&self.text)))
    }
}

fn page<'a>(name: &str, cx: &'a mut TestAppContext) -> (Entity<Page>, &'a mut VisualTestContext) {
    let data = std::env::temp_dir().join(format!("agentmind-{name}-{}", std::process::id()));
    let shared = Shared::made_up(data, cx);
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let (page, cx) = cx.add_window_view(|window, cx| {
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12).submit_on_enter(true));
        let chooser = cx.new(|cx| Chooser::new(shared, &text, window, cx));
        text.update(cx, |text, cx| text.focus(window, cx));
        let watch = cx.subscribe(&text, |page: &mut Page, _, event, _| {
            page.sent += usize::from(matches!(event, InputEvent::PressEnter { .. }));
        });
        Page { chooser, text, sent: 0, _watch: watch }
    });
    cx.run_until_parked();
    (page, cx)
}

fn session(agent: Agent) -> Target {
    Target::Session { id: "session:a".into(), agent: Some(agent), project: "shop".into(), folder: None, computer: None }
}

fn task(agent: Agent, computer: &str) -> Target {
    Target::Task { agent: Some(agent), account: None, computer: computer.into(), folder: "/none/shop".into() }
}

/// Types into an empty box, and then the agent has answered with these commands.
fn typed(page: &Entity<Page>, target: Target, words: &str, cx: &mut VisualTestContext) -> Vec<String> {
    page.update_in(cx, |page, window, cx| {
        page.text.update(cx, |text, cx| text.set_value("", window, cx));
        page.chooser.update(cx, |chooser, cx| chooser.aim(Some(target), window, cx));
    });
    cx.simulate_input(words);
    answer(
        page,
        Some(["compact", "review", "my-vercel-react", "vercel:react-best-practices", "vercel-react-view"]),
        cx,
    );
    rows(page, cx)
}

fn answer(page: &Entity<Page>, names: Option<[&str; 5]>, cx: &mut VisualTestContext) {
    page.update(cx, |page, cx| {
        page.chooser.update(cx, |chooser, cx| {
            let command = |name: &str| Command { name: name.into(), about: "Made up".into() };
            chooser.commands = names.map(|names| Ok(names.map(command).to_vec()));
            chooser.fill(cx);
        });
    });
    cx.run_until_parked();
}

fn rows(page: &Entity<Page>, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |page, cx| {
        let rows = page.chooser.read(cx).rows.iter();
        rows.filter_map(|row| if let Row::Command(command) = row { Some(command.name.clone()) } else { None }).collect()
    })
}

fn chips(page: &Entity<Page>, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |page, cx| page.text.read(cx).tokens().iter().map(|one| one.token().id().to_string()).collect())
}

fn value(page: &Entity<Page>, cx: &mut VisualTestContext) -> String {
    page.read_with(cx, |page, cx| page.text.read(cx).value().to_string())
}

#[gpui_kit::test]
fn a_skill_is_found_and_taken_within_a_text(cx: &mut TestAppContext) {
    let (page, cx) = page("skill", cx);
    let fitting = ["vercel:react-best-practices", "vercel-react-view", "my-vercel-react"];
    for (target, written) in [
        (session(Agent::Claude), "learn from /vercel:react-best-practices "),
        (session(Agent::Codex), "learn from $vercel:react-best-practices "),
        (task(Agent::Claude, HERE), "learn from /vercel:react-best-practices "),
    ] {
        assert_eq!(typed(&page, target, "learn from /vercel-react", cx), fitting);
        cx.simulate_keystrokes("enter");
        assert_eq!((value(&page, cx).as_str(), rows(&page, cx).len()), (written, 0));
        assert_eq!(chips(&page, cx), [written[11..].trim_end()]);
    }
    assert_eq!(page.read_with(cx, |page, _| page.sent), 0);

    typed(&page, session(Agent::Claude), "from  now on", cx);
    page.update(cx, |page, cx| page.text.update(cx, |text, cx| text.set_selected_range(5..5, cx)));
    cx.simulate_input("/view");
    answer(&page, Some(["a", "b", "c", "d", "vercel-react-view"]), cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(value(&page, cx), "from /vercel-react-view now on");
}

#[gpui_kit::test]
fn a_question_on_the_side_stands_in_the_list_where_the_session_can_answer(cx: &mut TestAppContext) {
    let (page, cx) = page("btw", cx);
    for (target, words, there) in [
        (session(Agent::Claude), "/b", vec!["btw"]),
        (session(Agent::Codex), "/b", vec!["btw"]),
        (session(Agent::Copilot), "/b", vec![]),
        (session(Agent::Claude), "see /b", vec![]),
        (task(Agent::Claude, HERE), "/b", vec![]),
    ] {
        assert!(typed(&page, target, words, cx).iter().filter(|name| *name == "btw").eq(there), "{words}");
    }
    // An agent can have one of its own, which stands there once.
    typed(&page, session(Agent::Claude), "/bt", cx);
    answer(&page, Some(["btw", "a", "b", "c", "d"]), cx);
    assert_eq!(rows(&page, cx), ["btw"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(value(&page, cx), "/btw ");
}

#[gpui_kit::test]
fn a_wish_offers_the_commands_of_the_agent_and_not_our_own(cx: &mut TestAppContext) {
    let (page, cx) = page("wish-commands", cx);
    page.update(cx, |page, cx| page.chooser.update(cx, |chooser, _| chooser.wish = Some("session:a wish".into())));
    typed(&page, session(Agent::Claude), "/", cx);
    answer(&page, Some(["btw", "wish", "compact", "c", "d"]), cx);
    assert_eq!(rows(&page, cx), ["compact", "c", "d"]);
}

#[gpui_kit::test]
fn a_known_skill_is_a_chip_also_when_it_was_typed_pasted_or_kept(cx: &mut TestAppContext) {
    let (page, cx) = page("known", cx);
    let data = std::env::temp_dir().join(format!("agentmind-known-{}", std::process::id()));
    let store = agentmind::store::Store::open(&data.join("graph.db")).unwrap();
    store.set_meta("skills", r#"["ship","compact"]"#).unwrap();
    page.read_with(cx, |page, cx| page.chooser.read(cx).shared.backend.overview().map(drop)).unwrap();
    typed(&page, session(Agent::Claude), "use /ship", cx);
    assert!(chips(&page, cx).is_empty(), "it can go on");
    cx.simulate_input(" and /etc now");
    cx.run_until_parked();
    assert_eq!((value(&page, cx).as_str(), chips(&page, cx)), ("use /ship and /etc now", vec!["/ship".to_string()]));
    let content = page.update(cx, |page, cx| page.chooser.update(cx, |chooser, cx| chooser.show("/compact it", cx).0));
    page.update_in(cx, |page, window, cx| page.text.update(cx, |text, cx| text.set_value(content, window, cx)));
    assert_eq!(chips(&page, cx), ["/compact"]);
    page.update_in(cx, |page, window, cx| {
        page.text.update(cx, |text, cx| text.set_value("pasted $ship", window, cx));
        page.chooser.update(cx, |chooser, cx| chooser.recognize(window, cx));
    });
    assert_eq!(chips(&page, cx), ["$ship"]);

    // The title of a session can have one too.
    let words = "see @\"Run /ship on main\" and /ship now";
    page.update_in(cx, |page, window, cx| {
        page.text.update(cx, |text, cx| text.set_value(words, window, cx));
        page.chooser.update(cx, |chooser, cx| {
            let named = Session { id: "session:b".into(), title: "Run /ship on main".into(), ..Session::default() };
            chooser.shared.sessions.replace(vec![Arc::new(named)]);
            chooser.recognize(window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!((value(&page, cx).as_str(), chips(&page, cx)), (words, vec![words[4..24].into(), "/ship".into()]));
}

#[gpui_kit::test]
fn a_draft_that_comes_back_has_its_colors(cx: &mut TestAppContext) {
    let (page, cx) = page("colors", cx);
    page.update_in(cx, |page, window, cx| {
        let (content, _) = page.chooser.update(cx, |chooser, cx| chooser.show("Make **this** faster", cx));
        page.text.update(cx, |text, cx| text.set_value(content, window, cx));
    });
    cx.run_until_parked();
    assert!(page.read_with(cx, |page, cx| !page.text.read(cx).decorations().is_empty()));
}

#[gpui_kit::test]
fn only_skills_are_offered_within_a_text_and_in_a_new_task(cx: &mut TestAppContext) {
    let (page, cx) = page("offered", cx);
    let mut count = |target: Target, words: &str| typed(&page, target, words, cx).len();
    assert_eq!([count(session(Agent::Claude), "/"), count(session(Agent::Codex), "/")], [6, 6]);
    assert_eq!([count(session(Agent::Claude), "use /"), count(session(Agent::Codex), "use /")], [4, 3]);
    assert_eq!([count(task(Agent::Claude, HERE), "/"), count(task(Agent::Codex, HERE), "/")], [4, 3]);
    cx.simulate_keystrokes("enter");
    assert_eq!(value(&page, cx), "$my-vercel-react ");

    page.update_in(cx, |page, window, cx| {
        page.chooser.update(cx, |chooser, cx| {
            let why = |chooser: &Chooser| chooser.no_commands().map(String::from);
            assert_eq!(why(chooser), None);
            chooser.aim(Some(task(Agent::Claude, HERE)), window, cx);
            assert_eq!(why(chooser).unwrap(), "Looking for commands");
            chooser.commands = Some(Ok(vec![Command { name: "compact".into(), about: String::new() }]));
            assert_eq!(why(chooser).unwrap(), "No commands or skills here");
            chooser.aim(Some(task(Agent::Claude, "made-up")), window, cx);
            assert_eq!(why(chooser).unwrap(), "Looking for commands", "its device has some too");
            chooser.aim(None, window, cx);
            assert_eq!(why(chooser).unwrap(), "Choose a project first");
        });
    });
}

#[gpui_kit::test]
fn a_copy_of_a_session_begins_with_no_command(cx: &mut TestAppContext) {
    let (page, cx) = page("copies", cx);
    page.update(cx, |page, cx| page.chooser.update(cx, |chooser, _| chooser.copies = true));
    assert!(typed(&page, session(Agent::Claude), "/", cx).is_empty());
    page.read_with(cx, |page, cx| {
        assert_eq!(page.chooser.read(cx).no_commands().unwrap(), "Only inside a text");
    });
    assert_eq!(typed(&page, session(Agent::Claude), "use /", cx).len(), 4);
    // For Codex a skill at the start is no command.
    assert_eq!(typed(&page, session(Agent::Codex), "/vercel-react", cx).len(), 3);
    cx.simulate_keystrokes("enter");
    assert_eq!(value(&page, cx), "$vercel:react-best-practices ");
}

#[gpui_kit::test]
fn a_slash_within_a_text_can_be_an_ordinary_letter(cx: &mut TestAppContext) {
    let (page, cx) = page("slash", cx);
    let sent = |cx: &mut VisualTestContext| page.read_with(cx, |page, _| page.sent);
    // While the commands are still being read, Enter waits for them only at the very start.
    for (words, sends) in [("/rev", 0), ("this /rev", 1)] {
        typed(&page, session(Agent::Claude), words, cx);
        answer(&page, None, cx);
        cx.simulate_keystrokes("enter");
        assert_eq!(sent(cx), sends, "{words}");
    }
    assert!(typed(&page, session(Agent::Claude), "this /nothing", cx).is_empty());
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(cx), 2);

    // One that nobody typed just now opens nothing, also when the text goes on behind it.
    page.update_in(cx, |page, window, cx| {
        page.text.update(cx, |text, cx| {
            text.set_value("", window, cx);
            text.replace("a pasted /vercel", window, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_input("-");
    assert!(rows(&page, cx).is_empty());
    assert!(page.read_with(cx, |page, cx| page.chooser.read(cx).open.is_none()));
}

#[gpui_kit::test]
fn another_agent_keeps_the_files_of_a_new_task(cx: &mut TestAppContext) {
    let (page, cx) = page("agents", cx);
    page.update_in(cx, |page, window, cx| {
        page.chooser.update(cx, |chooser, cx| {
            chooser.aim(Some(task(Agent::Claude, HERE)), window, cx);
            chooser.shared.drafts().named.insert("@cart.rs".into(), Named::File("cart.rs".into()));
            let content = chooser.content("See @cart.rs now".into());
            chooser.text.update(cx, |text, cx| text.set_value(content, window, cx));
            chooser.aim(Some(task(Agent::Codex, HERE)), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |page, cx| page.text.read(cx).tokens().len()), 1);
}

#[gpui_kit::test]
fn files_stay_when_reading_them_again_fails(cx: &mut TestAppContext) {
    let (page, cx) = page("files-stay", cx);
    page.update_in(cx, |page, window, cx| {
        page.chooser.update(cx, |chooser, cx| {
            chooser.aim(Some(task(Agent::Codex, "nobody")), window, cx);
            chooser.files = Some(Ok(Arc::new(Files::new(vec!["src/cart.rs".into()]))));
            chooser.read(Asks::File, cx);
        });
    });
    cx.run_until_parked();
    page.read_with(cx, |page, cx| assert!(matches!(page.chooser.read(cx).files, Some(Ok(_)))));
}

#[gpui_kit::test]
fn the_side_chat_offers_only_skills_that_have_a_file(cx: &mut TestAppContext) {
    let (page, cx) = page("aside-skills", cx);
    page.update(cx, |page, cx| {
        page.chooser.update(cx, |chooser, _| (chooser.aside, chooser.wish) = (true, Some("session:a aside".into())));
    });
    // None of the made-up ones has a `SKILL.md`, and `compact` only works in the session.
    assert!(typed(&page, session(Agent::Claude), "/", cx).is_empty());
    page.read_with(cx, |page, cx| {
        let chooser = page.chooser.read(cx);
        assert!(matches!(chooser.open, Some(Open::Fitting(Asks::Command, ..))));
        assert_eq!(chooser.no_commands().as_deref(), Some("No commands or skills here"));
    });
}
