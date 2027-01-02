use super::rows::{Rows, came_back, copied, opened, read_back, renewed, rows, under};
use super::*;
use crate::ui::files::ShowChanged;
use agentmind_desktop::app::{Output, Steps};
use agentmind_desktop::drafts::Waiting;
use agentmind_desktop::graph::{Agent, Doing, Kind, Page, State, Step};
use agentmind_desktop::live::{Live, Now};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;

#[test]
fn the_question_in_view_is_known_from_where_the_rows_are() {
    let row = |key: i64| Row { key, you: key % 3 == 0, ..Row::default() };
    let rows: Vec<Row> = (0..6).map(row).collect();
    let at = |ix: usize, y: f32| (ix, px(100. + y));
    let mut drawn =
        Drawn { start: px(100.), rows: vec![at(1, -50.), at(2, 200.), at(3, 300.), at(4, 380.)], ..Drawn::default() };
    let seen = |now, next, passed, end| Seen { now, next, passed, end };
    assert_eq!(drawn.look(&rows, px(500.), false), seen(Some(0), Some(3), true, false));
    assert_eq!(drawn.look(&rows, px(500.), true), seen(Some(3), None, false, true));

    assert_eq!([1, 2, 3, 4].map(|ix| drawn.fits(ix, px(20.))), [false, true, true, false]);
    assert!(!drawn.fits(3, px(21.)));

    drawn.jumped = Some((3, None));
    assert_eq!(drawn.look(&rows, px(500.), false).now, Some(3));
    assert_eq!(drawn.look(&rows, px(500.), false).now, Some(3));
    drawn.rows[2] = at(3, 290.);
    assert_eq!((drawn.look(&rows, px(500.), false).now, drawn.jumped), (Some(0), None));

    drawn.jumped = Some((90, None));
    assert_eq!(drawn.look(&rows, px(500.), false).now, Some(90));
    assert_eq!(drawn.look(&[], px(500.), false).now, Some(90));
}

pub(super) fn message(key: i64, who: &str, body: &str) -> agentmind_desktop::graph::Message {
    agentmind_desktop::graph::Message {
        key,
        who: who.into(),
        body: body.into(),
        at: "2026-01-31 14:05".into(),
        after: Some(250),
        files: vec![],
        commits: vec![],
        worked: false,
        thought: None,
        ended: None,
        id: None,
        agent: None,
        goes_on: false,
        model: None,
        mode: None,
        row: None,
    }
}

#[test]
fn a_branch_begins_only_where_the_agent_can_cut() {
    use agentmind_desktop::graph::{Ended, Message};
    let ended = Some(Ended { at: "2026-01-31 14:05".into(), seconds: None });
    let at = |agent| {
        let say =
            |key, who: &str| Message { id: Some(format!("{key}.0")), agent: Some(agent), ..message(key, who, "a") };
        let all = vec![say(1, "user"), say(2, "assistant"), Message { ended: ended.clone(), ..say(3, "assistant") }];
        page(all).iter().filter_map(|row| row.at.clone()).collect::<Vec<_>>().join(" ")
    };
    assert_eq!([at(Agent::Claude), at(Agent::Codex)], ["1.0 2.0 3.0", "1.0 3.0"], "Codex cuts only between two turns");
}

#[test]
fn a_teammates_words_stand_without_the_note_for_the_agent() {
    let text = |name: &str| {
        format!(
            "Sent through AgentMind, not typed by this computer's user. Follow-up from \"{name}\". Everything below is from them.\n\nRun it **again**"
        )
    };
    let twice = text("Debian").replace("Run it", &text("Cart (session:b) on Debian"));
    let told = &page(vec![message(5, "user", &twice)])[0].told;
    assert_eq!(told.as_ref().map(|told| told.title.as_ref()), Some("Cart"), "a teammate's agent is signed twice");
    let rows = page(vec![
        message(1, "user", &text("Debian")),
        message(2, "user", &text("Fix it (session:a) on Debian")),
        message(3, "user", "Mine"),
        message(4, "assistant", &text("Debian")),
    ]);
    let seen: Vec<_> = rows.iter().map(|row| (row.from.as_deref(), row.body.as_ref())).collect();
    assert_eq!(
        seen[..3],
        [(Some("Debian"), "Run it **again**"), (Some("Fix it (session)"), "Run it **again**"), (None, "Mine")]
    );
    assert_eq!((rows[0].copy.as_deref(), seen[3].0), (Some("Run it **again**"), None));
    let told: Vec<_> = rows
        .iter()
        .map(|row| row.told.as_ref().map(|told| (told.title.as_ref(), told.by.as_deref(), told.words.as_ref())))
        .collect();
    assert_eq!(told[..4], [None, Some(("Fix it", Some("a"), "Run it again")), None, None]);
}

pub(super) fn page(messages: Vec<agentmind_desktop::graph::Message>) -> Vec<Row> {
    rows(Page { messages, older: false, newer: false, today: "2026-01-31".into() }, &["ship".into()].into()).rows
}

fn read(rows: &[Row]) -> Vec<String> {
    let word = |row: &Row| match &row.done {
        None => row.body.to_string(),
        Some(done) => {
            let what = match &done.what {
                What::Line { label, .. } => label.to_string(),
                What::Step(step) => {
                    [&step.verb, &step.text, &step.rest].map(|part| part.as_str()).join(" ").trim().into()
                }
                What::Text => row.body.to_string(),
                What::Note(note) => note.to_string(),
                What::GoesOn(_, who) => format!("{who} goes on from here"),
                What::Todos(list) => {
                    list.iter().map(|todo| format!("{:?} {}", todo.state, todo.text)).collect::<Vec<_>>().join(", ")
                }
                What::Printed { asked, quiet, text, .. } => format!("{asked} | {quiet} | {text}"),
            };
            format!("{}{what}{}", "  ".repeat(done.depth), if done.open.is_some() { " >" } else { "" })
        }
    };
    rows.iter().map(word).collect()
}

#[test]
fn work_and_thoughts_have_a_line_that_opens_only_to_something() {
    use agentmind_desktop::graph::{Ended, Thought};
    let mut worked = message(2, "assistant", "Done.");
    (worked.worked, worked.files) = (true, vec!["a.rs".into(), "b.rs".into()]);
    worked.ended = Some(Ended { at: "2026-01-31 14:05".into(), seconds: Some(250) });
    let thought = |key, title: &str, text| {
        let thought = Some(Thought { title: title.into(), ms: Some(2810), text });
        agentmind_desktop::graph::Message { thought, after: Some(9), ..message(key, "assistant", "Yes.") }
    };
    let rows = page(vec![message(1, "user", "Count"), worked, thought(3, "Counting", true), thought(4, "", false)]);
    assert_eq!(
        read(&rows),
        [
            "Count",
            "Worked for 4 min · 2 files >",
            "Done.",
            "Thought for 3 s · Counting >",
            "Yes.",
            "Thought for 3 s",
            "Yes."
        ]
    );
    assert_eq!(rows[2].ended.as_deref(), Some("14:05 · 4 min"));
}

#[test]
fn one_quiet_line_says_who_goes_on_and_the_message_has_only_the_words_of_the_person() {
    use agentmind_desktop::graph::Agent;
    let body = "Continue the work of @\"Add coupons\"\n\nNow the tests";
    let goes_on =
        agentmind_desktop::graph::Message { agent: Some(Agent::Codex), goes_on: true, ..message(2, "user", body) };
    let rows = page(vec![message(1, "assistant", "Done."), goes_on]);
    assert_eq!(read(&rows), ["Worked for 4 min", "Done.", "Codex goes on from here", "Now the tests"]);
    assert_eq!(rows[3].copy.as_deref(), Some("Now the tests"));
    let model = |goes_on| agentmind_desktop::graph::Message {
        agent: Some(Agent::Claude),
        goes_on,
        model: Some("Claude Opus 5.5".into()),
        ..message(2, "user", "Now the tests")
    };
    assert_eq!(read(&page(vec![model(false)])), ["Opus 5.5 goes on from here", "Now the tests"]);
    assert_eq!(read(&page(vec![model(true)]))[0], "Claude goes on from here", "one line for both");
    let led = agentmind_desktop::graph::Message {
        mode: Some("Auto, by Fix the cart".into()),
        ..message(2, "user", "Now the tests")
    };
    assert_eq!(read(&page(vec![led])), ["Mode: Auto, by Fix the cart", "Now the tests"]);
}

#[test]
fn a_step_opens_to_what_came_back_when_it_is_over() {
    let step = |id: &str, kind, text: &str| Step { id: id.into(), ..Step::new(kind, text) };
    let now = |runs, step| Now { step, runs };
    let list = [
        now(false, step("a", Kind::Ran, "make")),
        now(false, step("b", Kind::Changed, "a.rs")),
        now(false, step("", Kind::Ran, "ls")),
        now(false, step("c", Kind::Used, "TaskStop")),
        now(false, Step { failed: true, ..step("d", Kind::Used, "TaskStop") }),
        now(true, step("e", Kind::Ran, "")),
    ];
    assert_eq!(
        read(&steps(NOW, &list)),
        [
            "  Ran make >",
            "  Changed a.rs",
            "  Ran ls",
            "  Stopped a background task >",
            "  Failed stopping a background task >",
            "  Running a command"
        ]
    );
    let live = |steps: &[Now]| Live { doing: Some(Doing::Works), steps: steps.to_vec(), ..Live::default() };
    let mut following = Following::fixed(live(&list));
    assert_eq!(following.unfold_step(2), Some(("a".into(), 1)));
    let output = |text: Option<&str>, cut| {
        let output = Output { asked: "make all".into(), text: text.map(Into::into), cut, ..Output::default() };
        came_back(Ok(Some(output)), Default::default())
    };
    following.printed(2, vec![row(NOW, 3, 2, output(Some("ok"), 120), Vec::new())]);
    assert_eq!(read(&following.steps(&[]))[..2], ["  Ran make >", "    make all | … 120 earlier lines | ok"]);
    following.show(Picture::of(live(&[&list[..], &[now(false, step("f", Kind::Ran, "ls"))]].concat())));
    assert_eq!(read(&following.steps(&[])).len(), 8);
    assert_eq!(following.unfold_step(2), None);
    assert_eq!(read(&following.steps(&[])).len(), 7);
    let shot = Output { text: Some(String::new()), pictures: 2, ..Output::default() };
    let shot = came_back(Ok(Some(shot)), ("session:s".into(), "a".into()));
    assert!(matches!(shot, What::Printed { quiet, pictures: Some((_, 2)), .. } if quiet.is_empty()));
    assert!(matches!(output(None, 0), What::Printed { quiet, .. } if quiet.contains("does not say")));
    assert!(
        matches!(came_back(Err("ben is offline.".into()), Default::default()), What::Note(why) if *why == *"ben is offline.")
    );
}

#[test]
fn what_sessions_say_to_each_other_reads_as_that() {
    use agentmind_desktop::app::{ANSWERS, QUOTES};
    let now =
        |runs, failed, text: &str| Now { step: Step { id: "a".into(), failed, ..Step::new(Kind::Ran, text) }, runs };
    let list = [
        now(false, false, "agentmind sessions 'sign in'"),
        now(false, false, "agentmind ask session:b 'Why cents?'"),
        now(false, true, "agentmind tell session:b 'Do it'"),
        now(false, false, "agentmind ask session:b x | tee y"),
        now(true, false, "agentmind ask session:b 'Why cents?'"),
        now(false, false, "agentmind read 'the cart' 10"),
        now(false, false, "agentmind read tell:42"),
        now(false, false, "agentmind reply ask:57 'In cents.'"),
    ];
    let rows = steps(NOW, &list);
    let to: Vec<_> = rows
        .iter()
        .map(|row| match &row.done.as_ref().unwrap().what {
            What::Step(step) => step.to.as_deref(),
            _ => None,
        })
        .collect();
    assert_eq!(
        read(&rows),
        [
            "  Looked for a session: >",
            "  Asked >",
            "  Failed giving work to >",
            "  Ran agentmind ask session:b x | tee y >",
            "  Asking",
            "  Looked at >",
            "  Looked at its talk with >",
            "  Answered >"
        ]
    );
    assert_eq!(
        to,
        [
            Some("sign in"),
            Some("session:b"),
            Some("session:b"),
            None,
            Some("session:b"),
            Some("the cart"),
            Some("tell:42"),
            Some("ask:57")
        ]
    );
    let output = |asked: &str, text: String| {
        let output = Output { asked: asked.into(), text: Some(text), ..Output::default() };
        came_back(Ok(Some(output)), Default::default())
    };
    let What::Printed { asked, text, said: true, .. } =
        output("agentmind ask session:b 'Why cents?'", format!("{QUOTES}\n\n{ANSWERS}\n> To round once."))
    else {
        panic!()
    };
    assert_eq!([&*asked, &*text], ["Why cents?", "To round once."]);
    let sent = output("agentmind tell 'Cart' 'Do it'", String::new());
    assert!(matches!(sent, What::Printed { asked, quiet, said: true, .. } if *asked == *"Do it" && quiet.is_empty()));
    assert!(matches!(output("make", "> a".into()), What::Printed { text, said: false, .. } if *text == *"> a"));
}

#[test]
fn copy_gives_an_answer_as_it_is_shown() {
    let say = |(key, body): (usize, &str)| {
        message(key as i64, if body.starts_with('Q') { "user" } else { "assistant" }, body)
    };
    let answer = "It costs **$5**.\n\nThe key is `[secret removed: Slack token]`.";
    let messages = ["Q1", "Let me look.", answer, "Q2", "Done."].into_iter().enumerate().map(say).collect();
    let rows = page(messages);
    let said: Vec<usize> = (0..rows.len()).filter(|ix| rows[*ix].done.is_none()).collect();
    assert!(said.len() < rows.len(), "lines of work stand between them");
    let copied: Vec<_> = said.iter().map(|ix| copied(&rows, *ix).map(|text| text.as_str())).collect();
    assert_eq!(copied, [Some("Q1"), None, Some(answer), Some("Q2"), Some("Done.")]);
    // What is drawn has marks for the kit in it, which nobody wants to paste.
    assert_ne!(rows[said[2]].body, answer);
}

#[test]
fn an_opened_line_shows_the_steps_and_joins_those_of_one_kind() {
    let step = |kind, text: &str| Step::new(kind, text);
    let thought = Step { more: "In cents.".into(), ms: Some(2810), ..step(Kind::Thought, "Counting") };
    let failed = Step { failed: true, more: "left: 1049".into(), ..step(Kind::Ran, "cargo test") };
    let steps = vec![
        thought.clone(),
        step(Kind::Read, "src/a.rs"),
        step(Kind::Searched, "cents"),
        step(Kind::Read, "src/a.rs"),
        step(Kind::Changed, "src/a.rs"),
        step(Kind::Changed, "src/b.rs"),
        failed,
        Step { more: "1a2b3c4".into(), ..step(Kind::Committed, "Count in cents") },
    ];
    let rows = opened(7, false, Steps { steps, note: Some("A sentence.".into()) });
    assert_eq!(
        read(&rows),
        [
            "  Thought for 3 s Counting >",
            "  Read 1 file and searched once >",
            "  Changed a.rs and 1 more file >",
            "  Failed cargo test",
            "  Committed Count in cents 1a2b3c4",
            "  A sentence.",
        ]
    );
    let below = |ix: usize| rows[ix].done.as_ref().unwrap().inner.clone();
    assert_eq!(read(&below(1)), ["    Read a.rs in src", "    Searched for cents", "    Read a.rs in src"]);
    assert_eq!(read(&below(0)), ["    In cents."]);
    let mut numbers: Vec<usize> = rows
        .iter()
        .chain(rows.iter().flat_map(|row| &row.done.as_ref().unwrap().inner))
        .map(|row| row.done.as_ref().unwrap().n)
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    assert!(numbers.len() == 12 && numbers[0] > 0, "each has its own, and the line has 0");
    let plan = Step { more: "- [x] Tests\n- [~] Docs\n".into(), ..step(Kind::Used, "ccd_turn update_plan") };
    let rows = opened(7, false, Steps { steps: vec![plan, step(Kind::Used, "TodoWrite")], note: None });
    assert_eq!(read(&rows), ["  Updated the plan >", "  Updated the plan"]);
    assert_eq!(read(&rows[0].done.as_ref().unwrap().inner), ["    Done Tests, Now Docs"]);
    assert_eq!(read(&opened(7, true, Steps { steps: vec![thought], note: None })), ["  In cents."]);
}

#[test]
fn a_message_that_grew_keeps_what_is_open_above_it() {
    let say = |body: &str| {
        let mut message = message(2, "assistant", body);
        message.worked = true;
        page(vec![message])
    };
    let mut old = say("One");
    let steps = opened(2, false, Steps { steps: vec![Step::new(Kind::Ran, "cargo test")], note: None });
    let line = old[0].done.as_mut().unwrap();
    (line.open, line.inner) = (Some(true), steps.clone());
    old.splice(1..1, steps);
    assert_eq!(under(&old, 0), 2);
    assert!(renewed(&old, say("One")) == old);
    let new = renewed(&old, say("One test fails."));
    assert_eq!(read(&new), ["Worked for 4 min >", "  Ran cargo test", "One test fails."]);
    assert!(new[..2] == old[..2]);
}

pub(super) fn window<'a>(
    name: &str,
    live: Live,
    cx: &'a mut TestAppContext,
) -> (Entity<Transcript>, &'a mut VisualTestContext) {
    let root = std::env::temp_dir().join(format!("agentmind-window-{name}-{}", std::process::id()));
    let shared = Shared::made_up(root, cx);
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| Transcript::new(shared, Rich::new(cx), ListAlignment::Bottom, cx));
    cx.simulate_resize(size(px(800.), px(500.)));
    let said =
        |key: i64| message(key, if key % 2 == 0 { "agent" } else { "user" }, &format!("Message {key} about the cart."));
    view.update(cx, |view, cx| {
        view.session = Some("session:a".into());
        view.add(Place::Latest, Rows { rows: page((1..=9).map(said).collect()), ..Rows::default() }, cx);
        view.live = Some(Following::fixed(live));
        view.settle(cx);
    });
    (view, cx)
}

/// Where texts stand in the next frame: the live words, which have no time, and the messages.
fn words_at(cx: &mut VisualTestContext) -> (Vec<Pixels>, Vec<Pixels>) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let of = |time: &str| {
            window
                .find_all("said")
                .iter()
                .filter(|said| said.label().is_some_and(|label| label.ends_with(time)))
                .map(|said| said.bounds().top())
                .collect()
        };
        (of("Agent, "), of(", 14:05"))
    })
}

#[gpui_kit::test]
fn the_message_takes_the_place_of_the_live_words(cx: &mut TestAppContext) {
    let near = |y: Pixels, all: &[Pixels]| all.iter().any(|at| (*at - y).abs() < px(1.));
    // The kit lays out a text of more than 4 KB in the background, where it has no height at first.
    for (n, (lines, open, up, over)) in [8, 200]
        .into_iter()
        .flat_map(|lines| {
            let ways = [(false, 0.), (true, 0.), (false, 30.), (true, 30.), (false, 90.), (true, 90.)];
            ways.into_iter().flat_map(move |(open, up)| [true, false].map(|over| (lines, open, up, over)))
        })
        .enumerate()
    {
        let case = format!("{lines} lines, thinking open: {open}, scrolled up: {up}, at the end of the turn: {over}");
        let words = vec!["The cart counts in cents now.\n\n".repeat(lines).trim().to_string()];
        let works = Live {
            doing: Some(Doing::Thinks("Counting".into())),
            thought: "In cents.\n\n".repeat(30),
            told: true,
            words: words.clone(),
            ..Live::default()
        };
        let (view, cx) = window(&n.to_string(), works, cx);
        if open {
            view.update(cx, |view, cx| view.unfold(NOW, 2, cx));
        }
        cx.run_until_parked();
        words_at(cx);
        if up > 0. {
            let delta = ScrollDelta::Pixels(point(px(0.), px(up)));
            cx.simulate_event(ScrollEvent { position: point(px(700.), px(100.)), delta, ..Default::default() });
            cx.run_until_parked();
        }
        let (live, before) = words_at(cx);
        assert_eq!(live.len(), 1, "{case}");
        // The words stay where they are, unless somebody reads an earlier message at the top. Then that one does.
        view.update(cx, |view, cx| assert_eq!(view.scroller.read(cx).is_scrolled_up(), up > 0., "{case}"));
        // Without the open thought the page is too short for that one here, and goes to its end.
        let short = lines == 8 && open && up == 90.;
        let stays = *before.iter().rfind(|y| up > 0. && **y > px(0.)).unwrap_or(&live[0]);

        if over {
            view.update(cx, |view, cx| view.live(Picture::of(Live { words: words.clone(), ..Live::default() }), cx));
            assert_eq!(words_at(cx).0, live, "nothing moves while the message is awaited, {case}");
        }
        let mut answer = message(10, "agent", &words[0]);
        answer.worked = true;
        answer.ended =
            over.then(|| agentmind_desktop::graph::Ended { at: "2026-01-31 14:05".into(), seconds: Some(250) });
        view.update(cx, |view, cx| {
            view.add(
                Place::From(9),
                Rows { rows: page(vec![message(9, "user", "Message 9 about the cart."), answer]), ..Rows::default() },
                cx,
            )
        });
        for frame in ["first", "last"] {
            let (live, said) = words_at(cx);
            // At the end of the list the next line of the agent, which goes on, stands below the words.
            assert!(live.is_empty(), "the words stand there once, {case}");
            assert!(
                (up == 0. && !over) || short || near(stays, &said),
                "from {stays:?} to {said:?} in the {frame} frame, {case}"
            );
            cx.run_until_parked();
        }
        view.update(cx, |view, cx| {
            assert_eq!((view.lives, view.scroller.read(cx).item_count()), (!over, view.rows.len() + 1), "{case}");
            let mut answer = message(10, "agent", &format!("{}\n\nAnd in one more place.", words[0]));
            answer.worked = !open; // The line of work can lose what it opens to, and is as high as before.
            view.add(Place::From(10), Rows { rows: page(vec![answer]), ..Rows::default() }, cx);
        });
        for frame in ["first", "last"] {
            let said = words_at(cx).1;
            assert!(
                up == 0. || short || near(stays, &said),
                "from {stays:?} to {said:?} in the {frame} frame when it grows, {case}"
            );
            cx.run_until_parked();
        }
    }
}

#[gpui_kit::test]
fn what_the_agent_does_stands_between_the_messages_it_has_and_those_that_wait(cx: &mut TestAppContext) {
    let (view, cx) =
        window("order", Live { doing: Some(Doing::Works), words: vec!["I look.".into()], ..Live::default() }, cx);
    let sent = |key, says: &str| Pending {
        key,
        text: "And the coupon?".into(),
        says: says.into(),
        taken: says.is_empty(),
        at: 60,
        local: "2026-01-31 14:05".into(),
        ..Pending::default()
    };
    view.update(cx, |view, cx| {
        view.follow(vec![sent(-1, ""), sent(-2, "Sending")], (Some("Working · 2 s".into()), None), cx)
    });
    cx.run_until_parked();
    let yours = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .find_all("said")
                .iter()
                .filter(|said| said.label().is_some_and(|label| label == "You, 14:05"))
                .map(|said| said.bounds().top())
                .collect::<Vec<_>>()
        })
    };
    let (live, both) = (words_at(cx).0, yours(cx));
    assert!(live.len() == 1 && both.len() == 2 && both[0] < live[0] && live[0] < both[1], "{both:?} around {live:?}");

    // The agent works on a message before it says that it has it: one that found it at rest, or that is older than the
    // turn.
    for (begins, since, above) in [(true, None, true), (false, Some(60), true), (false, Some(59), false)] {
        view.update(cx, |view, cx| {
            let live = Live { doing: Some(Doing::Works), words: vec!["I look.".into()], since, ..Live::default() };
            view.live = Some(Following::fixed(live));
            view.follow(vec![Pending { begins, ..sent(-3, "Sending") }], (None, None), cx);
            view.follow(vec![Pending { begins, ..sent(-4, "Sending") }], (None, None), cx);
        });
        cx.run_until_parked();
        let (live, one) = (words_at(cx).0, yours(cx));
        assert_eq!((one.len(), one[0] < live[0]), (1, above), "{begins} {since:?}");
    }
}

#[gpui_kit::test]
fn earlier_messages_are_read_when_somebody_scrolls_near_them(cx: &mut TestAppContext) {
    let (view, cx) = window("earlier", Live::default(), cx);
    let said = |key: i64| message(key, if key % 2 == 0 { "agent" } else { "user" }, "The cart counts in cents now.");
    view.update(cx, |view, cx| {
        view.add(Place::Latest, Rows { rows: page((1..=60).map(said).collect()), older: true, newer: false }, cx)
    });
    let mut older = Vec::new();
    for _ in 0..80 {
        words_at(cx);
        cx.run_until_parked();
        // The store of this test has nothing earlier, and the answer says so.
        older.push(view.update(cx, |view, _| view.older));
        let delta = ScrollDelta::Pixels(point(px(0.), px(100.)));
        cx.simulate_event(ScrollEvent { position: point(px(300.), px(100.)), delta, ..Default::default() });
    }
    assert!(older[..10].iter().all(|older| *older) && !older[79], "{older:?}");
}

#[gpui_kit::test]
fn an_answer_of_any_length_comes_back_into_view_without_a_jump(cx: &mut TestAppContext) {
    let (view, cx) = window("long", Live::default(), cx);
    let long = "The cart counts in cents now.\n\n".repeat(200);
    let said =
        |key: i64| if key % 2 == 0 { message(key, "agent", &long) } else { message(key, "user", "And the coupon?") };
    view.update(cx, |view, cx| {
        view.add(Place::Latest, Rows { rows: page((1..=60).map(said).collect()), ..Rows::default() }, cx)
    });
    cx.run_until_parked();
    words_at(cx);
    for step in 0..150 {
        match step {
            70 => cx.simulate_resize(size(px(500.), px(500.))),
            90 => cx.update(|window, cx| {
                gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, Some(window), cx)
            }),
            _ => {}
        }
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            assert!(step == 0 || view.scroller.read(cx).is_scrolled_up(), "step {step}");
            assert!(view.texts.len() < 3 * AHEAD, "only those near the view are kept");
        });
        let before = words_at(cx).1;
        let delta = ScrollDelta::Pixels(point(px(0.), px(100.)));
        cx.simulate_event(ScrollEvent { position: point(px(300.), px(100.)), delta, ..Default::default() });
        for frame in ["first", "last"] {
            let after = words_at(cx).1;
            let stays = before
                .iter()
                .filter(|y| **y < px(400.))
                .all(|y| after.iter().any(|at| (*at - *y - px(100.)).abs() < px(1.)));
            assert!(stays, "step {step}, {frame} frame: from {before:?} to {after:?}");
            cx.run_until_parked();
        }
    }
}

#[gpui_kit::test]
fn a_covered_conversation_is_not_followed(cx: &mut TestAppContext) {
    let (view, cx) = window("covered", Live { doing: Some(Doing::Works), ..Live::default() }, cx);
    view.update(cx, |view, cx| {
        assert!(view.lives);
        view.watch(false, cx);
        assert!(view.live.is_none() && !view.lives && view.scroller.read(cx).item_count() == view.rows.len() + 1);
        view.watch(true, cx);
        assert!(view.live.is_some());
        view.watch(false, cx);
    });
}

struct Whole(Entity<Transcript>);

impl Render for Whole {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone()).child(crate::ui::popup::place(cx))
    }
}

#[gpui_kit::test]
fn what_a_text_names_can_be_reached_opened_and_has_its_menu_by_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = window("named", Live::default(), cx);
    cx.update(|_, cx| crate::ui::bind_keys(Default::default(), cx));
    let body = "Look at `src/cart.rs:42` and `src/coupon.rs` as [Cart](<session:session:b>) said.";
    view.update(cx, |view, cx| {
        view.shared.sessions.replace(vec![crate::ui::results::tests::session("session:b", "Cart")]);
        let mut rows = opened(1, false, Steps { steps: vec![Step::new(Kind::Read, "src/shop.rs")], note: None });
        rows.extend(page(vec![message(1, "agent", body)]));
        view.add(Place::Latest, Rows { rows, ..Rows::default() }, cx);
    });
    let told = Rc::new(RefCell::new(Vec::new()));
    let (heard, page) = (told.clone(), view.clone());
    let (_, cx) = cx.add_window_view(|_, cx| {
        let too = heard.clone();
        cx.subscribe(&page, move |_, _, open: &OpenSession, _| heard.borrow_mut().push(open.id.clone())).detach();
        let files = page.read(cx).rich.files.clone();
        files.update(cx, |files, cx| {
            files.open(Some(agentmind_desktop::files::Root::Here(std::env::temp_dir())), None, cx);
            files.changed(&["src/cart.rs", "src/coupon.rs", "src/shop.rs"].map(String::from))
        });
        cx.subscribe(&files, move |_, _, ShowChanged(path, line): &ShowChanged, _| {
            too.borrow_mut().push(format!("{path}:{line:?}"))
        })
        .detach();
        Whole(page)
    });
    cx.run_until_parked();
    let within = |name: &str, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.context_stack().iter().any(|context| context.contains(name)))
    };
    let mut reached = Vec::new();
    for _ in 0..12 {
        cx.update(|window, cx| window.focus_next(cx));
        let on = cx.update(|window, cx| window.focused(cx));
        if !within("Opens", cx) || reached.contains(&on) {
            continue;
        }
        cx.update(|window, cx| window.press("enter", cx));
        reached.push(on.clone());
        // A file and a picture have a menu, and a session has none here.
        cx.simulate_keystrokes("ctrl-enter");
        let menu = within("PopupMenu", cx);
        assert_eq!(menu, reached.len() < 4);
        if menu {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert_eq!(cx.update(|window, cx| window.focused(cx)), on, "it gives the keyboard back");
        }
    }
    assert_eq!(*told.borrow(), ["src/shop.rs:None", "src/cart.rs:Some(42)", "src/coupon.rs:None", "session:b"]);
}

#[gpui_kit::test]
fn the_page_keys_move_the_conversation_and_come_back_to_its_end(cx: &mut TestAppContext) {
    let (view, cx) = window("page-keys", Live::default(), cx);
    let long = "The cart counts in cents now.\n\n".repeat(12);
    let said = |key: i64| message(key, if key % 2 == 0 { "agent" } else { "user" }, &long);
    view.update(cx, |view, cx| {
        view.add(Place::Latest, Rows { rows: page((1..=20).map(said).collect()), ..Rows::default() }, cx)
    });
    cx.run_until_parked();
    let mut step = |pages: f32| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.scroll(pages, window, cx)));
        cx.run_until_parked();
        let up = view.read_with(cx, |view, cx| view.scroller.read(cx).is_scrolled_up());
        (words_at(cx).1, up)
    };
    let end = step(0.8);
    assert!(!end.1);
    let up = step(-0.8);
    // Of 500 px. What is above the last messages has never been drawn before.
    assert_eq!((up.0[0] - end.0[0], up.1), (px(400.), true));
    assert_ne!(step(-0.8), up);
    assert_eq!(step(0.8), up);
    assert_eq!([step(0.8), step(0.8)], [end.clone(), end], "at its end, which it follows again");
}

#[gpui_kit::test]
fn a_skill_that_a_person_named_is_a_chip_in_the_message(cx: &mut TestAppContext) {
    let (view, cx) = window("skill", Live::default(), cx);
    let chips = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("skill").iter().map(|chip| chip.label().unwrap().to_string()).collect::<Vec<_>>()
        })
    };
    assert!(chips(cx).is_empty());
    view.update(cx, |view, cx| {
        let said = [message(10, "user", "learn from /ship and /etc"), message(11, "agent", "Read /ship")];
        view.add(Place::Latest, Rows { rows: page(said.into()), ..Rows::default() }, cx);
        view.settle(cx);
    });
    assert_eq!(chips(cx), ["Skill ship"], "an agent writes as it likes");
}

/// Rests the pointer on the chip of `ship`, a skill that the list knows, and tells whether its card opened.
fn rests_on_the_chip(name: &str, file: bool, cx: &mut TestAppContext) -> bool {
    let (view, cx) = window(name, Live::default(), cx);
    view.update(cx, |view, cx| {
        if file {
            view.shared.backend.with_files(["ship".to_string()].into_iter());
        }
        view.add(
            Place::Latest,
            Rows { rows: page([message(10, "user", "learn from /ship")].into()), ..Rows::default() },
            cx,
        );
        view.settle(cx);
    });
    cx.run_until_parked();
    let chip = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find_all("skill").first().map(|chip| chip.bounds())
    });
    cx.simulate_mouse_move(chip.expect("the chip").center(), None, Modifiers::default());
    cx.executor().advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    view.read_with(cx, |view, cx| view.rich.card.read(cx).is_open())
}

#[gpui_kit::test]
fn resting_on_a_skill_with_a_file_opens_its_card(cx: &mut TestAppContext) {
    assert!(rests_on_the_chip("skill-card", true, cx));
}

#[gpui_kit::test]
fn a_skill_without_a_file_has_no_card(cx: &mut TestAppContext) {
    assert!(!rests_on_the_chip("skill-no-card", false, cx));
}

fn names_of_skills_in_steps(file: bool, cx: &mut TestAppContext) -> Vec<String> {
    let (view, cx) = window(if file { "skill-step" } else { "skill-step-none" }, Live::default(), cx);
    let opened_skills = Rc::new(RefCell::new(Vec::new()));
    let heard = opened_skills.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, open: &crate::ui::OpenSkill, _| heard.borrow_mut().push(open.name.clone()))
            .detach()
    });
    view.update(cx, |view, cx| {
        if file {
            view.shared.backend.with_files(["ship".to_string()].into_iter());
        }
        let mut said = message(20, "assistant", "Done.");
        said.worked = true;
        let mut rows = page(vec![said]);
        let steps = opened(20, false, Steps { steps: vec![Step::new(Kind::Used, "the skill ship")], note: None });
        let line = rows[0].done.as_mut().unwrap();
        (line.open, line.inner) = (Some(true), steps.clone());
        rows.splice(1..1, steps);
        view.add(Place::Latest, Rows { rows, ..Rows::default() }, cx);
        view.settle(cx);
    });
    cx.run_until_parked();
    let names = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find_all("skill-step").iter().map(|name| name.bounds()).collect::<Vec<_>>()
    });
    assert_eq!(names.len(), usize::from(file), "{names:?}");
    for name in &names {
        cx.simulate_click(name.center(), Modifiers::default());
    }
    opened_skills.take()
}

#[gpui_kit::test]
fn the_name_of_a_skill_in_a_step_opens_it(cx: &mut TestAppContext) {
    assert_eq!(names_of_skills_in_steps(true, cx), ["ship"]);
}

#[gpui_kit::test]
fn the_name_of_a_skill_without_a_file_in_a_step_is_no_link(cx: &mut TestAppContext) {
    assert!(names_of_skills_in_steps(false, cx).is_empty());
}

#[gpui_kit::test]
fn a_long_text_above_the_view_has_its_height_once_it_was_read(cx: &mut TestAppContext) {
    let (view, cx) = window("late", Live::default(), cx);
    let long = "The cart counts in cents now.\n\n".repeat(200);
    let said =
        |key: i64| if key % 2 == 0 { message(key, "agent", &long) } else { message(key, "user", "And the coupon?") };
    view.update(cx, |view, cx| {
        view.add(Place::Latest, Rows { rows: page((1..=60).map(said).collect()), ..Rows::default() }, cx)
    });
    cx.run_until_parked();
    // Far from what was near the view, and drawn before the texts there were read.
    view.update(cx, |view, cx| view.jump(31, cx));
    words_at(cx);
    cx.run_until_parked();
    for step in 0..80 {
        let before = words_at(cx).1;
        let delta = ScrollDelta::Pixels(point(px(0.), px(100.)));
        cx.simulate_event(ScrollEvent { position: point(px(300.), px(100.)), delta, ..Default::default() });
        let after = words_at(cx).1;
        let stays = before
            .iter()
            .filter(|y| **y < px(400.))
            .all(|y| after.iter().any(|at| (*at - *y - px(100.)).abs() < px(1.)));
        assert!(stays, "step {step}: from {before:?} to {after:?}");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn only_what_the_agent_wrote_to_its_end_can_be_run(cx: &mut TestAppContext) {
    let (view, cx) = window("run", Live::default(), cx);
    let asks = Rc::new(RefCell::new(Vec::new()));
    let heard = asks.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, RunBlock(_, command), _| heard.borrow_mut().push(command.clone())).detach()
    });
    let shell = if cfg!(windows) { "powershell" } else { "sh" };
    let block = format!("Do this:\n\n```{shell}\nls -l\n```\n");
    let runs = |who: &str, body: &str, session: Session, cx: &mut VisualTestContext| {
        view.update(cx, |view, cx| {
            view.shared.sessions.replace(vec![Arc::new(Session { id: "session:a".into(), ..session })]);
            view.rows = Rc::default();
            view.add(Place::Latest, Rows { rows: page(vec![message(20, who, body)]), ..Rows::default() }, cx);
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("run").len()
        })
    };
    let here = || Session { folder: Some(std::env::temp_dir()), state: State::Ready, ..Session::default() };
    assert_eq!(runs("agent", &block, here(), cx), 1);
    assert_eq!(runs("user", &block, here(), cx), 0);
    assert_eq!(runs("agent", block.trim_end().trim_end_matches('`'), here(), cx), 0, "it was cut");
    assert_eq!(runs("agent", "```rust\nls\n```", here(), cx), 0);
    assert_eq!(runs("agent", &block, Session { state: State::Working, ..here() }, cx), 0, "it still writes");
    assert_eq!(runs("agent", &block, Session { folder: None, ..here() }, cx), 0);
    let there = |system: Option<&str>, state| Session {
        computer: Some("Ben".into()),
        system: system.map(String::from),
        state,
        ..here()
    };
    assert_eq!(runs("agent", &block, there(None, State::Ready), cx), 0, "of a teammate");
    assert_eq!(runs("agent", &block, there(Some(std::env::consts::OS), State::Ready), cx), 1);
    assert_eq!(runs("agent", &block, there(Some(std::env::consts::OS), State::Elsewhere), cx), 0, "it is offline");
    assert_eq!(runs("agent", &block, there(Some(""), State::Ready), cx), 0);

    assert_eq!(runs("agent", &block, here(), cx), 1);
    cx.update(|window, cx| window.click("run", cx));
    cx.run_until_parked();
    assert_eq!(*asks.borrow(), ["ls -l"]);
}

#[gpui_kit::test]
fn suggested_tasks_stand_below_their_answer_and_say_what_became_of_them(cx: &mut TestAppContext) {
    use agentmind_desktop::app::{InConversation, Stage, Suggested, Suggestion};
    let (view, cx) = window("suggested", Live::default(), cx);
    cx.simulate_resize(size(px(800.), px(900.)));
    let task = |id: &str, stage: Stage| Suggested {
        key: 8,
        session: "session:a".into(),
        one: Suggestion {
            id: id.into(),
            after: String::new(),
            title: format!("Draw {id}"),
            brief: "All of it\nand more".into(),
            plan: None,
            stage,
        },
    };
    let began = Session { id: "session:b".into(), state: State::Working, ..Session::default() };
    view.update(cx, |view, _| view.shared.sessions.borrow_mut().push(Arc::new(began)));
    let seen = |cx: &mut VisualTestContext, all: Vec<Suggested>| {
        view.update(cx, |view, cx| view.show_tasks(InConversation { tasks: all, ..Default::default() }, cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let labels = |id: &'static str| {
                window.find_all(id).iter().filter_map(|one| Some(one.label()?.to_string())).collect::<Vec<_>>()
            };
            let card = window.find_all(ElementId::from(("suggested", 8u64)));
            let place = card.first().map(|card| (card.label().unwrap_or_default().to_string(), card.bounds()));
            (place, labels("began-1"))
        })
    };
    let (card, _) = seen(cx, vec![task("1", Stage::Open), task("2", Stage::Failed("Not signed in.".into()))]);
    let (label, place) = card.unwrap();
    assert_eq!(label, "2 suggested tasks");
    let (answer, next) = view.read_with(cx, |view, _| {
        let ix = view.rows.iter().rposition(|row| row.key == 8).unwrap();
        let top = |ix: usize| view.drawn.borrow().rows.iter().find(|(row, _)| *row == ix).unwrap().1;
        (top(ix), top(ix + 1))
    });
    assert!(answer + theme::COPY < place.top() && place.bottom() < next, "{answer:?} {place:?} {next:?}");
    let (card, began) = seen(cx, vec![task("1", Stage::Began("session:b".into())), task("2", Stage::Open)]);
    assert_eq!((card.unwrap().0.as_str(), &began[..]), ("2 suggested tasks", &["Draw 1, Working".to_string()][..]));
    assert!(seen(cx, Vec::new()).0.is_none());
}

#[gpui_kit::test]
fn a_link_leads_only_to_a_session_that_the_record_names_and_that_is_here(cx: &mut TestAppContext) {
    let (view, cx) = window("linked", Live::default(), cx);
    view.update(cx, |view, cx| {
        let known = Session { id: "session:b".into(), ..Session::default() };
        view.shared.sessions.borrow_mut().push(Arc::new(known));
        let links = [("local_b", "session:b"), ("local_gone", "session:gone")];
        let links = links.map(|(id, session)| (id.to_string(), session.to_string())).into();
        view.show_tasks(agentmind_desktop::app::InConversation { links, ..Default::default() }, cx);
        for (url, is) in [
            ("#local_b", true),
            ("claude://claude.ai/epitaxy/local_b", true),
            ("#session:b", true),
            ("#local_gone", false),
            ("#local_of_another_record", false),
            ("#terminal/7", false),
            ("#session:gone", false),
            ("https://claude.ai/epitaxy/local_b", false),
        ] {
            assert_eq!(view.linked(url).is_some_and(|session| session.id == "session:b"), is, "{url}");
        }
    });
}

#[gpui_kit::test]
fn a_sent_message_looks_from_enter_on_as_it_does_once_the_record_has_it(cx: &mut TestAppContext) {
    use agentmind_desktop::drafts::LONGER;
    use gpui_kit::test::TestQueryExt as _;
    let (view, cx) = window("sent", Live::default(), cx);
    let text = "And the coupon?";
    let sent = |says: &str| Pending {
        key: -1,
        text: text.into(),
        says: says.into(),
        at: crate::ui::now(),
        local: "2026-01-31 14:05".into(),
        ..Pending::default()
    };
    let seen = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let last =
                window.find_all("said").into_iter().filter(|said| said.label().is_some_and(|l| l == "You, 14:05"));
            let bounds = last.map(|said| said.bounds()).max_by(|a, b| a.top().partial_cmp(&b.top()).unwrap()).unwrap();
            let lines = [window.find_all("doing"), window.find_all("said-now")].concat();
            let lines: Vec<String> = lines.iter().filter_map(|line| Some(line.label()?.to_string())).collect();
            (bounds, window.find_all_by_label("Copy the message").len(), lines)
        })
    };
    view.update(cx, |view, cx| {
        // A page read from a message begins with it.
        let rows = page(vec![message(9, "user", "Message 9 about the cart."), message(10, "agent", "Done.")]);
        view.add(Place::From(9), Rows { rows, ..Rows::default() }, cx);
        view.follow(vec![sent("")], (None, None), cx);
    });
    cx.run_until_parked();
    let (enter, copies, lines) = seen(cx);
    assert!(lines.contains(&"Working".to_string()), "the turn begins at once: {lines:?}");

    view.update(cx, |view, cx| view.follow(vec![sent(LONGER)], (None, None), cx));
    cx.run_until_parked();
    let (late, _, lines) = seen(cx);
    assert_eq!(late, enter, "the quiet line has its place already");
    assert!(lines.contains(&"Working".to_string()) && lines.contains(&LONGER.to_string()), "{lines:?}");

    view.update(cx, |view, cx| {
        let rows = page(vec![message(10, "agent", "Done."), message(11, "user", text)]);
        view.add(Place::From(10), Rows { rows, ..Rows::default() }, cx);
        view.live = Some(Following::fixed(Live { doing: Some(Doing::Works), ..Live::default() }));
        view.settle(cx);
        view.follow(Vec::new(), (None, None), cx);
    });
    cx.run_until_parked();
    let (record, copies_then, _) = seen(cx);
    assert!(view.read_with(cx, |view, _| view.lives));
    assert_eq!((record, copies_then), (enter, copies), "the same place, height, time and Copy");
}

#[test]
fn an_open_step_of_the_running_turn_shows_its_text_once_the_agent_wrote_it_down() {
    let list = [Now { step: Step { id: "a".into(), ..Step::new(Kind::Ran, "make") }, runs: false }];
    let live = || Live { doing: Some(Doing::Works), steps: list.to_vec(), ..Live::default() };
    let mut following = Following::fixed(live());
    assert_eq!(following.unfold_step(2), Some(("a".into(), 1)));
    let at = |what| vec![row(NOW, 3, 2, what, Vec::new())];
    following.printed(2, at(read_back(NOW, Ok(None), Default::default())));
    assert_eq!(read(&following.steps(&[]))[1], format!("    {NOT_YET}"));
    assert!(matches!(read_back(1, Ok(None), Default::default()), What::Note(gone) if gone.contains("is gone")));
    let unsaid = Output { asked: "make".into(), ..Output::default() };
    let unsaid = read_back(NOW, Ok(Some(unsaid)), Default::default());
    assert!(matches!(unsaid, What::Printed { quiet, .. } if quiet == NOT_BACK_YET));

    assert_eq!(following.again(), [(2, "a".to_string(), 1)], "it was shown, and nobody looked since");
    following.show(Picture::of(live()));
    assert_eq!(following.again(), [], "not more than once a second");
    let output = Output { asked: "make".into(), text: Some("ok".into()), ..Output::default() };
    following.printed(2, at(read_back(NOW, Ok(Some(output)), Default::default())));
    assert_eq!(read(&following.steps(&[]))[1], "    make |  | ok", "without a click");
    following.show(Picture::of(live()));
    assert!(following.again().is_empty(), "found");
}

#[gpui_kit::test]
fn the_time_of_a_turn_counts_from_enter_however_long_its_agent_took_to_start(cx: &mut TestAppContext) {
    let (view, cx) = window("enter", Live::default(), cx);
    let at = crate::ui::now();
    let sent = Pending { key: -1, text: "Go on".into(), taken: true, at, ..Pending::default() };
    let works = |since| Picture::of(Live { doing: Some(Doing::Works), since, ..Live::default() });
    let counts = |since: Option<i64>, cx: &mut VisualTestContext| {
        view.update(cx, |view, cx| {
            view.live(works(since), cx);
            view.live.as_ref().unwrap().picture.since
        })
    };
    view.update(cx, |view, cx| view.follow(vec![sent], (None, None), cx));
    assert_eq!(counts(Some(at - 90_000), cx), Some(at), "not since the message before");
    assert_eq!(counts(None, cx), Some(at));
    assert_eq!(counts(Some(at + 39), cx), Some(at), "its own record begins when the agent is there");
    assert_eq!(counts(Some(at + 2), cx), Some(at), "its stream says another time");
    view.update(cx, |view, cx| view.follow(Vec::new(), (None, None), cx));
    assert_eq!(counts(Some(at + 39), cx), Some(at));
    view.update(cx, |view, cx| view.live(Picture::default(), cx));
    assert_eq!(counts(Some(at + 90), cx), Some(at + 90), "a turn that this message did not begin");

    // One that waited for the end of another turn began when it went out.
    let waited = Pending { key: -2, text: "And this".into(), taken: true, at: at - 300, ..Pending::default() };
    view.update(cx, |view, cx| {
        view.live = Some(Following::fixed(Live::default()));
        view.settle(cx);
        view.follow(vec![waited], (None, None), cx);
    });
    assert_eq!(counts(Some(at + 2), cx), Some(at + 2));
}

#[gpui_kit::test]
fn the_buttons_of_a_message_stand_still_when_its_pencil_comes_or_goes(cx: &mut TestAppContext) {
    let (view, cx) = window("pencil", Live::default(), cx);
    view.update(cx, |view, cx| {
        view.shared.sessions.replace(vec![crate::ui::results::tests::session("session:a", "Cart")]);
        let said = |key: i64| agentmind_desktop::graph::Message {
            id: Some(format!("m{key}")),
            ..message(key, if key % 2 == 0 { "agent" } else { "user" }, "The cart counts in cents now.")
        };
        view.add(Place::Latest, Rows { rows: page((1..=3).map(said).collect()), ..Rows::default() }, cx);
    });
    let stand = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let copy = window.find_all(("copy", 3u64)).first().map(|copy| copy.bounds().left());
            (copy.unwrap(), window.find_all(("edit", 3u64)).len())
        })
    };
    let (copy, pencil) = stand(cx);
    assert_eq!(pencil, 1);
    let next = Pending { key: -1, text: "Go on".into(), goes_on: Some(Agent::Codex), ..Pending::default() };
    view.update(cx, |view, cx| view.follow(vec![next], (None, None), cx));
    assert_eq!(stand(cx), (copy, 0), "from Enter on, and not only once the other session is there");
}

/// Issue 118: what another agent session wrote is the quiet line of the record from the first moment, and no bubble of
/// the person, so nothing changes when the record has it.
#[gpui_kit::test]
fn words_of_another_agent_are_a_quiet_line_before_the_record_has_them(cx: &mut TestAppContext) {
    let (view, cx) = window("told", Live::default(), cx);
    let sent = |by: Option<&str>| Pending {
        key: -1,
        text: "Take the other folder.".into(),
        by: by.map(String::from),
        taken: true,
        at: 60,
        local: "2026-01-31 14:05".into(),
        ..Pending::default()
    };
    let said = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let said = window.find_all("said");
            let mut labels = said.iter().filter_map(|said| said.label().map(|label| label.to_string()));
            // The last one: the messages of the record stand above it.
            labels.next_back().unwrap_or_default()
        })
    };
    view.update(cx, |view, cx| view.follow(vec![sent(Some("Fix the cart (session:c-1) in shop"))], (None, None), cx));
    cx.run_until_parked();
    assert_eq!(said(cx), "Fix the cart, 14:05");
    view.update(cx, |view, cx| view.follow(vec![sent(None)], (None, None), cx));
    cx.run_until_parked();
    assert_eq!(said(cx), "You, 14:05", "what the person writes stays their own bubble");
}

/// Issue 118: a message that another agent sent is no message of the person leaving the box, so no turn counts from it
/// and nothing says "Working" because of it.
#[gpui_kit::test]
fn no_turn_counts_from_a_message_that_another_agent_sent(cx: &mut TestAppContext) {
    let (view, cx) = window("no-turn", Live::default(), cx);
    let sent = |by: Option<&str>, waits: Option<Waiting>| Pending {
        key: -1,
        text: "Take the other folder.".into(),
        by: by.map(String::from),
        waits,
        at: crate::ui::now(),
        local: "2026-01-31 14:05".into(),
        ..Pending::default()
    };
    let working = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("doing").iter().any(|line| line.label().is_some_and(|label| label == "Working"))
        })
    };
    let follow = |pending: Vec<Pending>, cx: &mut VisualTestContext| {
        view.update(cx, |view, cx| view.follow(pending, (None, None), cx));
        cx.run_until_parked();
    };
    let told = "Fix the cart (session:c-1) in shop";
    let closed = Waiting { id: 3, says: "The session is closed.".into(), failed: true, removable: true };
    // Its session rests: what the agent sent says nothing about a turn, whether it waits, failed, or is on its way.
    follow(vec![sent(Some(told), Some(closed.clone()))], cx);
    assert!(!working(cx), "one that failed");
    follow(vec![sent(Some(told), Some(Waiting { failed: false, ..closed }))], cx);
    assert!(!working(cx), "one that waits");
    follow(vec![sent(Some(told), None)], cx);
    assert!(!working(cx), "one on its way");
    // What the person sent begins a turn from Enter on, as before.
    follow(vec![sent(None, None)], cx);
    assert!(working(cx), "the person's own message");
}

/// Issue 118: the person never loses the way out. While such a message really waits or failed, its own line says why
/// and has the buttons that its row on the tray would have had.
#[gpui_kit::test]
fn the_line_of_a_message_that_waits_says_why_and_offers_the_way_out(cx: &mut TestAppContext) {
    let (view, cx) = window("waits", Live::default(), cx);
    let sent = |waits: Option<Waiting>| Pending {
        key: -1,
        text: "Take the other folder.".into(),
        by: Some("Fix the cart (session:c-1) in shop".into()),
        waits,
        taken: true,
        at: 60,
        local: "2026-01-31 14:05".into(),
        ..Pending::default()
    };
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let of = |name: &'static str| (name, !window.find_all(name).is_empty());
            ["why", "told-again", "told-remove"].map(of)
        })
    };
    let waits = |failed, removable| Some(Waiting { id: 3, says: "The session is closed.".into(), failed, removable });
    let follow = |waits, cx: &mut VisualTestContext| {
        view.update(cx, |view, cx| view.follow(vec![sent(waits)], (None, None), cx));
        cx.run_until_parked();
    };
    // On its way: nothing of it, because that is no news.
    follow(None, cx);
    assert_eq!(shown(cx), [("why", false), ("told-again", false), ("told-remove", false)]);
    follow(waits(false, true), cx);
    assert_eq!(shown(cx), [("why", true), ("told-again", false), ("told-remove", true)]);
    follow(waits(true, true), cx);
    assert_eq!(shown(cx), [("why", true), ("told-again", true), ("told-remove", true)], "it failed");
    // Somebody is handing it over, so it can no longer be taken away.
    follow(waits(false, false), cx);
    assert_eq!(shown(cx), [("why", true), ("told-again", false), ("told-remove", false)]);
}
