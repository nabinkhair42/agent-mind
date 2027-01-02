mod before;

use super::*;
use crate::ui::icons;
use agentmind_desktop::app::{Blocked, Choice, Login, Mode, Modes, Who, known};
use agentmind_desktop::drafts::{Another, Asked};
use agentmind_desktop::graph::{AskedQuestion, Kind, State};
use agentmind_desktop::layout::Layout;
use agentmind_desktop::task::Picked;
use gpui_kit::test::TestWindowExt as _;
// The kit has a `test` of its own.
use core::prelude::v1::test;

#[gpui_kit::test]
fn an_empty_box_stops_the_turn_that_runs_and_one_with_text_sends(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-stop-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    cx.update(gpui_kit::init);
    let session = Session {
        id: "session:a".into(),
        title: "Count".into(),
        project: "shop".into(),
        at: 0,
        state: State::Working,
        ..Default::default()
    };
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(shared, window, cx);
        composer.show(Arc::new(session.clone()), window, cx);
        composer
    });
    let mut button = |turn: Option<&str>, ended: bool, text: &str| {
        composer.update_in(cx, |composer, window, cx| {
            composer.works(turn.map(String::from), ended, cx);
            composer.input.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, _| {
            window.find_all("send").first().map(|button| button.label().unwrap().to_string()).unwrap_or_default()
        })
    };
    assert_eq!(
        [button(None, false, ""), button(Some("t"), false, ""), button(Some("t"), false, "And the coupon?")],
        ["Stop it in its agent", "Stop the agent", "Send the follow-up"],
        "where nobody can stop it from here the button says where"
    );
    assert_eq!(
        button(None, true, ""),
        "Send the follow-up",
        "the page saw the end before the list of sessions says it"
    );
    // A stop that is on its way stands there also for a page that was opened since.
    composer.update_in(cx, |composer, window, cx| {
        composer.works(None, false, cx);
        composer.input.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        let stopping = Session { state: State::Stopping, ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.show(Arc::new(stopping), window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.find_all("send")[0].label().unwrap().to_string(), "Stopping");
    });
    // The page turns to a session that cannot choose, while the one before is still asked for its models and modes.
    composer.update_in(cx, |composer, window, cx| {
        let (one, other) =
            (Session { id: "session:b".into(), state: State::Ready, ..session.clone() }, session.clone());
        composer.show(Arc::new(one), window, cx);
        assert!(composer.chooses().is_some());
        composer.show(Arc::new(Session { id: "session:c".into(), state: State::Looking, ..other }), window, cx);
        assert!(composer.chooses().is_none());
    });
    cx.run_until_parked();
    composer.update_in(cx, |composer, window, cx| {
        assert!(composer.models.is_none() && composer.modes.is_none(), "that was the other session");
        composer.show(Arc::new(session.clone()), window, cx);
    });
    assert!(icons::Icons.load("stop.svg").unwrap().is_some());
    let mut asks = |open| {
        let asked = Permission {
            id: "p".into(),
            open,
            lasting: open.then(|| "Bash(cargo *)".into()),
            question: false,
            kind: Kind::Ran,
            about: "cargo publish".into(),
            text: "cargo publish".into(),
            asks: Vec::new(),
            reads: Vec::new(),
        };
        composer.update(cx, |composer, cx| composer.asks(Some(asked), false, cx));
        cx.run_until_parked();
        cx.update(|window, _| {
            (
                window.find_all("permission")[0].label().unwrap().to_string(),
                window.find_all("allow").len()
                    + window.find_all("allow-session").len()
                    + window.find_all("lasting").len(),
                window.find_all("deny").len(),
            )
        })
    };
    assert_eq!([asks(true), asks(false)], [1, 0].map(|n| ("The agent wants to run this".to_string(), 3 * n, n)));
    composer.update(cx, |composer, cx| {
        let mut long = composer.question.read(cx).permission.clone().unwrap();
        (long.open, long.text) = (true, "cargo publish\n".repeat(80));
        composer.asks(Some(long), false, cx);
    });
    cx.run_until_parked();
    for _ in 0..12 {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        if cx.update(|window, _| window.find_all("deny")[0].try_focused() == Ok(Some(true))) {
            break;
        }
    }
    let at =
        |cx: &mut VisualTestContext| composer.read_with(cx, |composer, cx| composer.question.read(cx).asked.offset().y);
    assert_eq!(at(cx), px(0.));
    cx.dispatch_action(crate::ui::PageDown);
    assert!(at(cx) < px(0.));
    cx.dispatch_action(crate::ui::PageUp);
    assert_eq!(at(cx), px(0.));

    // A copied message has the names of a session and a file only as words.
    std::fs::write(data.join("cart.rs"), "").unwrap();
    let words = "@\"Start From Zero\" and @cart.rs, not @gone.rs";
    composer.update_in(cx, |composer, window, cx| {
        let named = Session { id: "session:b".into(), title: "Start From Zero".into(), ..Session::default() };
        composer.shared.sessions.replace(vec![Arc::new(named)]);
        let here = Session { folder: Some(data.clone()), ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.input.update(cx, |input, cx| input.set_value(words.to_string(), window, cx));
        composer.chooser.update(cx, |chooser, cx| {
            chooser.aim(Some(chooser::Target::session(&here)), window, cx);
            chooser.recognize(window, cx);
        });
    });
    cx.run_until_parked();
    composer.read_with(cx, |composer, cx| {
        let input = composer.input.read(cx);
        let chips: Vec<_> = input.tokens().iter().map(|token| words[token.range()].to_string()).collect();
        assert_eq!((chips, &*input.value()), (vec!["@\"Start From Zero\"".into(), "@cart.rs".to_string()], words));
        assert_eq!(composer.chooser.read(cx).named(cx)[0].id, "session:b");
    });

    let mut way = |blocked: Option<Blocked>| {
        let blocked = blocked.map(|why| why.to_string());
        let closed = Session {
            state: State::Closed,
            agent: Some(Agent::Codex),
            folder: Some("/none/shop".into()),
            blocked,
            ..Session::clone(&session)
        };
        composer.update_in(cx, |composer, window, cx| {
            composer.input.update(cx, |input, cx| input.set_value("", window, cx));
            composer.show(Arc::new(closed), window, cx);
            assert!(!composer.open());
        });
        cx.run_until_parked();
        cx.update(|window, _| {
            assert!(["send", "mode"].into_iter().all(|control| window.find_all(control).is_empty()));
            // The update of its agent, as in Settings > Providers, stands in place of it.
            window.find_all("open-in").len() + window.find_all("update").len()
        })
    };
    assert_eq!([way(None), way(Some(Blocked::UpdateCodex)), way(Some(Blocked::FolderGone))], [1, 1, 0]);
    let _ = std::fs::remove_dir_all(data); // Windows does not delete an open file.
}

/// Its session is not asked for anything, so no program of an agent starts.
pub(super) fn resting<'a>(
    data: &std::path::Path,
    session: Session,
    cx: &'a mut TestAppContext,
) -> (Entity<Composer>, &'a mut VisualTestContext) {
    let shared = Shared::made_up(data.into(), cx);
    cx.update(gpui_kit::init);
    cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(shared, window, cx);
        let session = Session { id: "session:a".into(), state: State::Ready, ..session };
        composer.question.update(cx, |question, _| question.of(&session));
        composer.session = Some(Arc::new(session));
        composer
    })
}

#[gpui_kit::test]
fn a_question_whose_answer_was_lost_takes_another_one(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-lost-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let question = Permission {
        id: "q".into(),
        open: true,
        lasting: None,
        question: true,
        kind: Kind::Used,
        about: String::new(),
        text: String::new(),
        asks: vec![AskedQuestion { text: "Which one?".into(), own: true, ..AskedQuestion::default() }],
        reads: Vec::new(),
    };
    composer.update(cx, |composer, cx| composer.asks(Some(question.clone()), true, cx));
    cx.run_until_parked();
    composer.update(cx, |composer, cx| {
        let asking = composer.question.read(cx).asking_words.clone().unwrap();
        asking.update(cx, |asking, _| asking.sent = true);
        composer.asks(Some(question), false, cx);
        assert!(composer.shared.drafts().problem("session:a").unwrap().contains("Answer it again"));
        assert!(!asking.read(cx).sent);
    });
    // In its own field the key of Send now answers, as Enter does, and sends nothing from the box.
    composer.update_in(cx, |composer, window, cx| {
        composer.input.update(cx, |input, cx| input.set_value("And then?", window, cx));
        composer.question.read(cx).asking_words.clone().unwrap().update(cx, |asking, cx| asking.focus(window, cx));
    });
    cx.run_until_parked();
    cx.simulate_input("The first");
    composer.update_in(cx, |composer, window, cx| {
        composer.pressed_send_now(window, cx);
        assert!(composer.question.read(cx).asking_words.clone().unwrap().read(cx).sent);
        assert_eq!(composer.input.read(cx).value().as_ref(), "And then?");
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_model_that_cannot_be_used_keeps_the_text_until_the_person_decides(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-unusable-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let picked =
        Picked { model: Some(Model { id: "a/glm-6".into(), name: "GLM 6".into(), ..Model::default() }), effort: None };
    composer.update_in(cx, |composer, window, cx| {
        let session = composer.session.clone().unwrap();
        composer.shared.drafts().choose(&session, picked.clone());
        composer.models = Some(Err("OpenCode did not answer.".into()));
        composer.input.update(cx, |input, cx| input.set_value("Go on".to_string(), window, cx));
        composer.shared.drafts().trouble("session:a", "The follow-up was not moved.".into());
        cx.notify();
    });
    cx.run_until_parked();
    let lines = |window: &mut Window| ["send-error", "put-away", "keep-own"].map(|id| window.find_all(id).len());
    cx.update(|window, _| assert_eq!(lines(window), [1, 1, 0], "one line at a time, and it can be put away"));
    composer.update_in(cx, |composer, window, cx| {
        composer.send(false, window, cx);
        assert_eq!((composer.chooser.read(cx).whole(cx).as_str(), composer.picked()), ("Go on", Some(picked)));
        assert!(composer.shared.drafts().clone().next("session:a").is_none(), "nothing left");
    });
    cx.run_until_parked();
    cx.update(|window, _| assert_eq!(lines(window), [0, 0, 1], "what holds the text back"));
    composer.update(cx, |composer, cx| composer.keep_own(composer.unusable().unwrap().step.unwrap(), cx));
    cx.run_until_parked();
    cx.update(|window, _| assert!(window.find_all("keep-own").is_empty()));
    composer.update_in(cx, |composer, window, cx| {
        assert_eq!(composer.picked(), None);
        composer.send(false, window, cx);
        assert_eq!(
            composer.shared.drafts().clone().next("session:a").map(|(_, next)| next.text).as_deref(),
            Some("Go on")
        );
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_session_that_the_new_account_cannot_read_offers_a_quote(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-sealed-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let session = |failed: Option<Blocked>| Session {
        agent: Some(Agent::Codex),
        account: Some(Login::default()),
        failed: failed.map(|why| why.to_string()),
        id: "session:a".into(),
        state: State::Ready,
        ..Session::default()
    };
    let failure = |why| Followup { id: 1, text: "Go on".into(), failed: Some(why), ..Followup::default() };
    let (composer, cx) = resting(&data, session(None), cx);
    for (failed, offers) in [(Some(Blocked::OtherThoughts), 1), (Some(Blocked::OpenElsewhere), 0), (None, 0)] {
        composer.update(cx, |composer, cx| {
            composer.session = Some(Arc::new(session(failed)));
            composer.queue = failed.map(|why| failure(why.to_string())).into_iter().collect();
            cx.notify();
        });
        cx.run_until_parked();
        let found = cx.update(|window, _| ["quote", "again", "send-there"].map(|id| window.find_all(id).len()));
        let there = usize::from(failed == Some(Blocked::OpenElsewhere));
        assert_eq!(found, [offers, usize::from(failed.is_some()) - there, there], "{failed:?}");
    }
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_folder_without_its_yes_is_trusted_only_on_its_own_device(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-trust-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let session = |computer: Option<&str>| Session {
        agent: Some(Agent::Claude),
        computer: computer.map(String::from),
        folder: Some(data.join("shop")),
        id: "session:a".into(),
        state: State::Ready,
        ..Session::default()
    };
    let failed = Followup {
        id: 1,
        text: "hi".into(),
        failed: Some(Blocked::FolderNotTrusted.to_string()),
        ..Followup::default()
    };
    let (composer, cx) = resting(&data, session(None), cx);
    for (computer, trust) in [(None, 1), (Some("Studio"), 0)] {
        composer.update(cx, |composer, cx| {
            composer.session = Some(Arc::new(session(computer)));
            composer.queue = vec![failed.clone()];
            cx.notify();
        });
        cx.run_until_parked();
        let found = cx.update(|window, _| ["trust", "again"].map(|id| window.find_all(id).len()));
        assert_eq!(found, [trust, 1 - trust], "{computer:?}");
    }
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn what_waits_or_failed_shows_its_pictures(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-small-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let copies: Vec<_> =
        (0..5).map(|_| agentmind::pictures::keep(&data, png.get_ref().as_slice()).unwrap().unwrap()).collect();
    let (composer, cx) = resting(&data, Session::default(), cx);
    let row = |id: i64, count: usize, failed: Option<String>| {
        let text = agentmind_desktop::pictures::with("Like this", &copies[..count]);
        Followup { id, text, failed, ..Followup::default() }
    };
    composer.update(cx, |composer, cx| {
        composer.queue = vec![row(1, 2, None), row(2, 5, Some("No.".into())), row(3, 0, None)];
        composer.read_small(cx);
        cx.notify();
    });
    cx.run_until_parked();
    let tiles = |ix: usize, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let all = window.find_all(("small", ix));
            all.iter().map(|tile| tile.label().unwrap().to_string()).collect::<Vec<_>>()
        })
    };
    assert_eq!(tiles(1, cx), ["Picture 2 of 2", "Picture 2 of 5"]);
    assert_eq!(
        (tiles(3, cx), tiles(4, cx).len()),
        (vec!["Picture 4 of 5".to_string()], 0),
        "it stands for the last two"
    );
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn enter_puts_a_message_into_the_queue_and_the_other_key_into_the_turn(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-enter-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    composer.update_in(cx, |composer, window, cx| {
        let works =
            Session { state: State::Working, joins: true, ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.session = Some(Arc::new(works));
        for (enter_joins, other, now) in
            [(false, false, false), (false, true, true), (true, false, true), (true, true, false)]
        {
            composer.shared.layout.update(|layout| Layout { enter_joins, ..layout });
            composer.input.update(cx, |input, cx| input.set_value("And the coupon?", window, cx));
            composer.send(other, window, cx);
            // The task that brings it to the engine has not run yet.
            let sent = composer.shared.drafts().clone().next("session:a").unwrap();
            assert_eq!(sent.1.now, now, "{enter_joins} {other}");
            composer.shared.drafts().came_back("session:a", String::new());
            composer.shared.drafts().write("session:a", String::new());
        }
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn only_what_the_running_turn_takes_has_send_now_and_the_rest_says_why(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-takes-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let mode = |id: &str, name: &str| Mode { id: id.into(), name: name.into(), ..Mode::default() };
    let waits = |id: i64, mode: &str| Followup {
        id,
        text: format!("text {id}"),
        editable: true,
        at: Some(now()),
        choice: Choice { mode: Some(mode.into()), ..Choice::default() },
        ..Followup::default()
    };
    composer.update(cx, |composer, cx| {
        let works = Session {
            state: State::Working,
            joins: true,
            agent: Some(Agent::Codex),
            ..Session::clone(composer.session.as_ref().unwrap())
        };
        composer.session = Some(Arc::new(works));
        let (full, read) = (mode("full-access", "Full access"), mode("read-only", "Read only"));
        composer.modes = Some(Modes { now: Some(full.clone()), all: vec![read, full], ..Modes::default() });
        composer.queue = vec![waits(7, "read-only"), waits(8, "full-access")];
        cx.notify();
    });
    cx.run_until_parked();
    let (buttons, words) = cx.update(|window, _| {
        let words =
            window.find_all("held").iter().filter_map(|held| Some(held.label()?.to_string())).collect::<Vec<_>>();
        (window.find_all("send-now").len(), words)
    });
    assert_eq!(buttons, 1, "the other one would be refused: {words:?}");
    composer.update_in(cx, |composer, window, cx| {
        let starts = composer.goes_now(&composer.queue[0]).unwrap().unwrap_err();
        assert_eq!(starts.short, "Starts with Read only");
        assert!(composer.goes_now(&composer.queue[1]) == Some(Ok(())));
        // From an empty box the key takes the first one that can go.
        composer.pressed_send_now(window, cx);
        assert_eq!(composer.pressed, 8);
        // While one is edited it saves that, as Enter does, and pushes nothing.
        (composer.busy, composer.pressed) = (Vec::new(), 0);
        composer.start_editing(7, window, cx);
        composer.input.update(cx, |input, cx| input.set_value("text seven", window, cx));
        composer.focus(window, cx);
        composer.pressed_send_now(window, cx);
        assert_eq!((composer.edited(), composer.pressed), (None, -1));
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn the_mode_is_asked_for_again_with_each_read_of_the_record_until_that_shows_it(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-late-mode-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    composer.update_in(cx, |composer, window, cx| {
        let full = Mode { id: "full-access".into(), ..Mode::default() };
        let choice = Choice { mode: Some(full.id.clone()), ..Choice::default() };
        let record = |last: i64| vec![(3, Arc::<str>::from("hello"), None), (last, "before".into(), None)];
        // `record` says how far it was read when the modes were asked for.
        let asked = |composer: &mut Composer, last: i64, cx: &mut Context<Composer>| {
            composer.arrange(Some(&record(last)), cx);
            composer.record.1
        };
        composer.shared.drafts().choose_mode("session:a", full.clone());
        assert_eq!(asked(composer, 4, cx), None, "nothing went out with it");
        composer.shared.drafts().leave("session:a", "go".into(), Vec::new(), false, choice, now());
        composer.shared.drafts().queued("session:a", 7, "go");
        let known = composer.shared.drafts().known("session:a");
        let sending = Followup { id: 7, text: "go".into(), sending: true, at: Some(now()), ..Followup::default() };
        composer.show_queue((vec![sending], Vec::new()), known, "", window, cx);
        assert_eq!([asked(composer, 4, cx), asked(composer, 5, cx)], [Some(4), Some(5)]);
        assert_eq!(composer.mode_now().as_deref(), Some("full-access"), "the turn began with it");
        composer.shared.drafts().is_in("session:a", &Modes { now: Some(full.clone()), ..Modes::default() });
        assert_eq!(asked(composer, 6, cx), Some(5), "the record shows it");
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn the_words_of_a_waiting_message_in_the_record_ask_for_the_queue_once(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-doubt-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = asked.clone();
    let _watch = cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, did, _| count.set(count.get() + usize::from(matches!(did, Did::Sent))))
    });
    let said = |key: i64, words: &str| (key, Arc::<str>::from(words), None);
    let (before, after) = ([said(3, "hello")], [said(3, "hello"), said(4, "go on")]);
    let look = |record: &[Asked], reads: bool, cx: &mut VisualTestContext| {
        composer.update_in(cx, |composer, window, cx| {
            let works = Session { state: State::Working, ..Session::clone(composer.session.as_ref().unwrap()) };
            composer.session = Some(Arc::new(works));
            if reads {
                let known = composer.shared.drafts().known("session:a");
                let waits = Followup { id: 7, text: "go on".into(), at: Some(now()), ..Followup::default() };
                composer.show_queue((vec![waits], Vec::new()), known, "", window, cx);
            }
            composer.arrange(Some(record), cx);
        });
        cx.run_until_parked();
        composer.read_with(cx, |composer, _| composer.queue.len())
    };
    assert_eq!((look(&before, true, cx), asked.take()), (1, 0));
    look(&after, false, cx);
    assert_eq!(asked.take(), 1, "somebody typed the same words in the terminal, or its agent has it");
    assert_eq!((look(&after, true, cx), asked.take()), (1, 0), "it still waits, so it is on the tray");
    let _ = std::fs::remove_dir_all(data);
}

fn is_of(data: &std::path::Path, agent: Agent, id: &str, name: &str) {
    let who = Who { name: name.into(), ..Who::default() };
    agentmind::accounts::note_who(data, agent, Some(id), Some(&who)).unwrap();
}

#[gpui_kit::test]
fn another_account_is_offered_only_until_somebody_goes_on(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-credit-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let work = agentmind::accounts::add(&data, Agent::Claude).unwrap();
    is_of(&data, Agent::Claude, &work.id, "Ana Lee");
    let session = Session {
        agent: Some(Agent::Claude),
        account: Some(Login::default()),
        paused: Some(Paused::Credit { until: None }),
        ..Session::default()
    };
    let (composer, cx) = resting(&data, session, cx);
    let offers = |cx: &mut VisualTestContext| {
        composer.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, _| window.find_all("Continue with Ana Lee").len())
    };
    assert_eq!(offers(cx), 1);
    // The row leaves the credit to the line, but not to a red one that stands in its place.
    let words = |failed: &str, cx: &mut VisualTestContext| {
        composer.update(cx, |composer, cx| {
            composer.queue = vec![Followup { id: 1, text: "Go on".into(), ..Followup::default() }];
            composer.shared.drafts().forgive("session:a");
            if !failed.is_empty() {
                composer.shared.drafts().trouble("session:a", failed.into());
            }
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, _| window.find_all("held").len())
    };
    assert_eq!([words("", cx), words("It was not moved.", cx), words("", cx)], [0, 1, 0]);
    composer.update(cx, |composer, _| {
        let another = Another { agent: Agent::Claude, picked: Default::default(), account: Some(work.id), mode: None };
        composer.shared.drafts().leave_to("session:a", another, "Continue".into(), Vec::new(), 0);
    });
    assert_eq!(offers(cx), 0);
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn an_answer_goes_to_the_question_that_was_seen(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-seen-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let question = |id: &str| Permission {
        id: id.into(),
        open: true,
        lasting: None,
        question: true,
        kind: Kind::Used,
        about: String::new(),
        text: String::new(),
        asks: vec![AskedQuestion { text: "Which one?".into(), own: true, ..AskedQuestion::default() }],
        reads: Vec::new(),
    };
    composer.update(cx, |composer, cx| composer.asks(Some(question("a")), true, cx));
    cx.run_until_parked();
    let answering = composer.update(cx, |composer, cx| {
        composer.asks(Some(question("b")), true, cx);
        composer
            .question
            .read(cx)
            .asking_words
            .clone()
            .unwrap()
            .update(cx, |_, cx| cx.emit(crate::ui::composer::asking::Answered(Vec::new())));
        composer.question.read(cx).answering.clone()
    });
    assert_eq!(answering, None, "nothing is sent before the event arrived");
    assert_eq!(
        composer.read_with(cx, |composer, cx| composer.question.read(cx).answering.clone()).as_deref(),
        Some("a")
    );
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn the_next_message_goes_to_the_agent_and_the_account_that_were_chosen(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-next-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let work = agentmind::accounts::add(&data, Agent::Claude).unwrap().id;
    let team = agentmind::accounts::add(&data, Agent::Codex).unwrap().id;
    is_of(&data, Agent::Claude, &work, "Work");
    is_of(&data, Agent::Codex, &team, "Team");
    let session = Session {
        agent: Some(Agent::Claude),
        folder: Some("/none/shop".into()),
        account: Some(Login::default()),
        ..Session::default()
    };
    let (composer, cx) = resting(&data, session, cx);
    // Asked for its models, an agent of this computer would start.
    let silent = |composer: &mut Composer| composer.asking_other = Task::ready(());
    let label = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.find_all("send")[0].label().unwrap().to_string())
    };
    composer.update_in(cx, |composer, window, cx| {
        composer.shared.starters.borrow_mut().push(Agent::Codex);
        composer.shared.last.borrow_mut().accounts.insert(Agent::Codex.name().into(), team.clone());
        composer.input.update(cx, |input, cx| input.set_value("And the coupon?", window, cx));
        composer.switch_to(Some(work.clone()), cx);
        silent(composer);
    });
    assert_eq!(label(cx), "Go on with Work");
    // Each agent, with the account that its row takes, and its accounts beside it with the one that is used.
    let names = |cx: &mut VisualTestContext| {
        let rows = cx.update(|_, cx| other::rows(&composer, cx));
        let items = rows.iter().filter_map(|row| row.item()).take(2).map(|item| {
            let beside = item.beside.iter().filter_map(|row| row.item());
            let used = beside.clone().find(|login| login.now).map(|login| login.name.to_string());
            let note = item.note.as_ref().map(|note| note.to_string());
            (item.name.to_string(), item.now, note, beside.count(), used)
        });
        items.collect::<Vec<_>>()
    };
    let claude = |takes: &str, used: Option<&str>| {
        ("Claude Code".to_string(), used.is_some(), Some(takes.into()), 2, used.map(String::from))
    };
    let codex =
        |now: bool, used: Option<&str>| ("Codex".to_string(), now, Some("Team".into()), 2, used.map(String::from));
    assert_eq!(names(cx), [claude("Work", Some("Work")), codex(false, None)]);

    let send = |state: State, cx: &mut VisualTestContext| {
        composer.update_in(cx, |composer, window, cx| {
            composer.session = Some(Arc::new(Session { state, ..Session::clone(composer.session.as_ref().unwrap()) }));
            composer.send(false, window, cx);
            let text = composer.input.read(cx).value().to_string();
            (composer.shared.drafts().starting("session:a").cloned(), text)
        })
    };
    let text = "And the coupon?".to_string();
    assert_eq!(send(State::Working, cx), (None, text.clone()), "two would work in one folder");
    composer.update(cx, |composer, cx| {
        composer.switch_agent(Agent::Codex, cx);
        silent(composer);
        let gone = Model { id: "gone".into(), name: "GPT 5".into(), ..Model::default() };
        composer.others.push((
            Agent::Codex,
            Some(team.clone()),
            Ok(vec![Model { id: "six".into(), ..Model::default() }]),
        ));
        let picked = Picked { model: Some(gone), effort: Some("high".into()) };
        let mode = known(Agent::Codex, "read-only");
        let chosen = Another { picked, mode, ..composer.other().unwrap() };
        composer.take_other(Some(chosen.clone()), cx);
        composer.switch_agent(Agent::Cursor, cx);
        silent(composer);
        assert_eq!(composer.other().map(|other| (other.picked, other.mode)), Some((Picked::default(), None)));
        composer.take_other(None, cx);
        composer.switch_agent(Agent::Codex, cx);
        silent(composer);
        assert_eq!(composer.other(), Some(chosen), "with the model, the effort and the mode");
    });
    assert_eq!(label(cx), "Go on with Codex · Team");
    // Its own row takes the account of the session, which nobody asked about here.
    assert_eq!(names(cx), [claude("Looking", None), codex(true, Some("Team"))]);
    assert_eq!(send(State::Ready, cx), (None, text), "nothing else goes in its place");
    let modes = cx.update(|_, cx| other::modes(&composer, cx));
    assert!(modes.iter().filter_map(|row| row.item()).any(|item| item.name == "Read only"));
    let other = composer.read_with(cx, |composer, _| composer.other().unwrap());
    let notice = composer.read_with(cx, |composer, _| composer.cannot().unwrap().0);
    assert_eq!(notice.short, "GPT 5 is not offered now");
    assert_eq!((other.agent, other.account), (Agent::Codex, Some(team)), "the account of the last new task");
    let _ = std::fs::remove_dir_all(data);
}

/// Issue 125: nothing said why the last row of the others is not there.
#[gpui_kit::test]
fn the_modes_say_once_that_there_is_none_without_checks(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-checks-{}", std::process::id()));
    let session = Session { agent: Some(Agent::Cursor), folder: Some("/none/shop".into()), ..Session::default() };
    let (composer, cx) = resting(&data, session, cx);
    let lines = |cx: &mut VisualTestContext| {
        let rows = cx.update(|_, cx| choice::mode_rows(&composer, cx));
        let line = |row: &crate::ui::popup::Row| match row {
            crate::ui::popup::Row::Line(line) => Some(line.to_string()),
            _ => None,
        };
        rows.iter().filter_map(line).collect::<Vec<_>>()
    };
    let none = ["Cursor has no mode without checks"];
    composer.update(cx, |composer, _| {
        let all = vec![known(Agent::Cursor, "agent").unwrap()];
        composer.modes = Some(Modes { all, ..Modes::default() });
    });
    assert_eq!(lines(cx), none);
    let choose = |agent, session: Agent, cx: &mut VisualTestContext| {
        composer.update(cx, |composer, cx| {
            composer.session =
                Some(Arc::new(Session { agent: Some(session), ..Session::clone(composer.session.as_ref().unwrap()) }));
            composer.modes = Some(Modes { now: known(session, "plan"), ..Modes::default() });
            composer.switch_agent(agent, cx);
            composer.asking_other = Task::ready(());
        });
        lines(cx)
    };
    assert_eq!(choose(Agent::Cursor, Agent::Claude, cx), none, "also before a switch");
    assert!(choose(Agent::Codex, Agent::Claude, cx).is_empty(), "Codex has one");
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn the_button_shows_the_mode_of_the_turn_until_that_takes_the_chosen_one(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-turn-mode-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    composer.update(cx, |composer, _| {
        let rests = Session::clone(composer.session.as_ref().unwrap());
        composer.session =
            Some(Arc::new(Session { agent: Some(Agent::Claude), state: State::Working, joins: true, ..rests }));
    });
    let mut shows = |now: &str, for_turn: bool, switching: bool| {
        composer.update(cx, |composer, cx| {
            let modes = ["default", "bypassPermissions"].map(|id| known(Agent::Claude, id).unwrap());
            composer.shared.drafts().choose_mode("session:a", modes[1].clone());
            let now = known(Agent::Claude, now);
            composer.modes = Some(Modes { now, all: modes.into(), at_once: true, for_turn, ..Modes::default() });
            composer.switching = switching;
            cx.notify();
        });
        cx.run_until_parked();
        let label =
            cx.update(|window, _| window.find_all("Mode").first().and_then(|one| Some(one.label()?.to_string())));
        let stays = composer.read_with(cx, |composer, _| composer.mode_stays().is_some());
        (label.unwrap_or_default(), stays)
    };
    let (label, stays) = shows("default", true, false);
    assert!(label.starts_with("Mode: Manual, then Bypass permissions. Another session's message began"), "{label}");
    assert!(stays);
    assert_eq!(shows("default", true, true), ("Mode: Manual, then Bypass permissions".into(), false), "it is asked");
    assert_eq!(shows("bypassPermissions", true, false), ("Mode: Bypass permissions".into(), false));
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn the_model_keeps_its_place_when_another_agent_is_chosen(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-place-{}", std::process::id()));
    let session = Session {
        agent: Some(Agent::Codex),
        folder: Some("/none/shop".into()),
        blocked: Some(Blocked::UpdateCodex.to_string()),
        ..Session::default()
    };
    let (composer, cx) = resting(&data, session, cx);
    composer.update(cx, |composer, _| composer.shared.starters.borrow_mut().push(Agent::Claude));
    let left = |cx: &mut VisualTestContext| {
        composer.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, _| window.find_all("Model")[0].bounds().left())
    };
    assert!(composer.read_with(cx, |composer, _| !composer.open()));
    let before = left(cx);
    composer.update(cx, |composer, cx| {
        composer.switch_agent(Agent::Claude, cx);
        composer.asking_other = Task::ready(());
        assert!(composer.open());
    });
    assert_eq!(left(cx), before);
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn the_program_of_the_session_starts_only_for_a_message_to_it(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-readied-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session { agent: Some(Agent::Claude), ..Session::default() }, cx);
    let codex = || Another { agent: Agent::Codex, picked: Picked::default(), account: None, mode: None };
    let readied = |text: &str, other: Option<Another>, cx: &mut VisualTestContext| {
        composer.update_in(cx, |composer, window, cx| {
            composer.take_other(other, cx);
            composer.input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.insert(text.to_string(), window, cx);
            });
        });
        cx.run_until_parked();
        composer.read_with(cx, |composer, _| composer.readied.is_some())
    };
    assert!(!readied("And the coupon?", Some(codex()), cx));
    assert!(readied("And the coupon?", None, cx));
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_closed_menu_gives_the_keyboard_to_the_box(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-keyboard-{}", std::process::id()));
    let session = Session { agent: Some(Agent::Codex), folder: Some("/none/shop".into()), ..Session::default() };
    let (composer, cx) = resting(&data, session, cx);
    composer.update(cx, |composer, cx| {
        composer.shared.starters.borrow_mut().push(Agent::Claude);
        cx.notify();
    });
    cx.run_until_parked();
    let at = cx.update(|window, _| window.find_all("Model")[0].bounds().center());
    cx.simulate_click(at, Modifiers::default());
    let states = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        composer.update_in(cx, |composer, window, cx| {
            (composer.opener.read(cx).is_open(), composer.input.focus_handle(cx).is_focused(window))
        })
    };
    assert_eq!(states(cx), (true, false));
    cx.simulate_keystrokes("escape");
    assert_eq!(states(cx), (false, true));
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn from_the_choice_on_the_box_is_that_of_the_next_agent_and_nothing_changes_its_name(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-receiver-{}", std::process::id()));
    let session = Session {
        agent: Some(Agent::Codex),
        folder: Some("/none/shop".into()),
        account: Some(Login::default()),
        model: Some("GPT 5".into()),
        ..Session::default()
    };
    let (composer, cx) = resting(&data, session.clone(), cx);
    let shows = |cx: &mut VisualTestContext| {
        composer.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, _| {
            let of = |id: &'static str| {
                window.find_all(id).first().map(|one| (one.label().unwrap().to_string(), one.bounds()))
            };
            ["Model", "Mode", "context-window"].map(of)
        })
    };
    let chosen = composer.update(cx, |composer, cx| {
        composer.shared.starters.borrow_mut().push(Agent::Claude);
        composer.modes = Some(Modes { now: known(Agent::Codex, "workspace"), ..Modes::default() });
        let model = Model { id: "opus".into(), name: "Opus 5.5".into(), ..Model::default() };
        let picked = Picked { model: Some(model), effort: Some("high".into()) };
        let other = Another { agent: Agent::Claude, picked, account: None, mode: None };
        composer.take_other(Some(other.clone()), cx);
        other
    });
    let before = shows(cx);
    let label = |ix: usize| before[ix].as_ref().map(|(label, _)| label.clone()).unwrap_or_default();
    assert_eq!(label(0), "Model: Opus 5.5, effort: High");
    assert_eq!(label(1), "Mode: Accept edits");
    assert_eq!(label(2), "Claude starts fresh. Its context window is still empty.");

    // Enter, without the start of a program.
    composer.update(cx, |composer, _| {
        let mode = composer.receiver().unwrap().mode;
        let goes = Another { mode, ..chosen };
        composer.shared.drafts().leave_to("session:a", goes, "Go on".into(), Vec::new(), now());
    });
    assert_eq!(shows(cx), before, "while it starts");
    let says = |cx: &mut VisualTestContext| {
        composer.read_with(cx, |composer, _| words::sending(&composer.seen().unwrap()).unwrap().unwrap())
    };
    let send =
        |cx: &mut VisualTestContext| cx.update(|window, _| window.find_all("send")[0].label().unwrap().to_string());
    let waits = (says(cx), send(cx));
    assert_eq!(waits, ("Claude works. Your follow-up waits until it is done.".into(), "Stop the agent".into()));
    assert_eq!(composer.read_with(cx, |composer, _| composer.seen().unwrap().agent), Some(Agent::Claude));
    let menus = cx.update(|_, cx| [choice::model_rows(&composer, cx), choice::mode_rows(&composer, cx)]);
    assert!(menus.iter().all(|rows| matches!(rows.as_slice(), [crate::ui::popup::Row::Line(_)])));
    composer.update(cx, |composer, cx| {
        composer.queue = vec![Followup { id: 1, text: "Then this".into(), editable: true, ..Followup::default() }];
        cx.notify();
    });
    cx.run_until_parked();
    let row = cx.update(|window, _| window.find_all("text")[0].label().unwrap().to_string());
    assert!(row.starts_with("Waits until Claude is done"), "and not until the agent before is: {row}");
    composer.update(cx, |composer, _| composer.queue.clear());

    composer.update_in(cx, |composer, window, cx| {
        composer.shared.drafts().move_to("session:a", "session:b");
        let (agent, state) = (Some(Agent::Claude), State::Working);
        let new = Session { id: "session:b".into(), agent, state, stops: true, model: None, ..session };
        composer.show(Arc::new(new), window, cx);
    });
    assert_eq!(shows(cx), before, "until its own session says something");
    assert_eq!((says(cx), send(cx)), waits);
    composer.update(cx, |composer, _| composer.ended = true);
    assert_eq!(shows(cx)[2], before[2], "its first answer is there, and its usage is not read yet");
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn one_that_surely_cannot_start_is_not_sent_and_the_tray_says_why(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-cannot-{}", std::process::id()));
    let session = Session { agent: Some(Agent::Claude), folder: Some("/none/shop".into()), ..Session::default() };
    let (composer, cx) = resting(&data, session, cx);
    let lines = |why: &str, cx: &mut VisualTestContext| {
        composer.update_in(cx, |composer, window, cx| {
            composer.shared.starters.borrow_mut().push(Agent::Codex);
            composer.input.update(cx, |input, cx| input.set_value("And the coupon?", window, cx));
            let other = Another { agent: Agent::Codex, picked: Picked::default(), account: None, mode: None };
            composer.take_other(Some(other), cx);
            composer.others = vec![(Agent::Codex, None, Err(why.into()))];
        });
        cx.run_until_parked();
        cx.update(|window, _| ["sign-in", "ask-other"].map(|id| window.find_all(id).len()))
    };
    let sure =
        |cx: &mut VisualTestContext| composer.read_with(cx, |composer, _| composer.cannot().map(|(_, sure)| sure));
    assert_eq!((lines("codex did not answer in time.", cx), sure(cx)), ([0, 1], Some(false)), "Enter goes through");
    assert_eq!((lines("The codex command was not found on this computer.", cx), sure(cx)), ([0, 1], Some(true)));
    assert_eq!((lines("Codex is not signed in on this computer.", cx), sure(cx)), ([1, 0], Some(true)));
    let there = |state: State, cx: &mut VisualTestContext| {
        composer.update(cx, |composer, _| {
            composer.others = vec![(Agent::Codex, None, Ok(Vec::new()))];
            let session = Session::clone(composer.session.as_ref().unwrap());
            composer.session = Some(Arc::new(Session { computer: Some("Ana's Mac".into()), state, ..session }));
            composer.cannot().map(|(notice, sure)| (notice.short, sure))
        })
    };
    assert_eq!(there(State::Elsewhere, cx), Some(("Ana's Mac is offline".into(), true)));
    assert_eq!(there(State::Ready, cx), None);
    lines("Codex is not signed in on this computer.", cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.send(false, window, cx);
        composer.asking_other = Task::ready(());
        assert_eq!(composer.input.read(cx).value().as_ref(), "And the coupon?");
        assert!(composer.starting().is_none());
    });
    let _ = std::fs::remove_dir_all(data);
}

/// Issue 118: words of an agent are in no queue of the person, and their line says why they wait, or why they did not
/// go, in the words that their row on the tray used to have.
#[gpui_kit::test]
fn the_line_of_a_message_of_an_agent_says_what_its_row_on_the_tray_said(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-told-{}", std::process::id()));
    let works = Session { state: State::Working, joins: true, agent: Some(Agent::Claude), ..Session::default() };
    let (composer, cx) = resting(&data, works, cx);
    let told = |id: i64, failed: Option<&str>| Followup {
        id,
        text: format!("text {id}"),
        from: Some("Fix the cart (session)".into()),
        by: Some("Fix the cart (session:c-1) in shop".into()),
        failed: failed.map(String::from),
        at: Some(now() - 60),
        ..Followup::default()
    };
    let waits = composer.update(cx, |composer, cx| {
        composer.all = vec![told(7, None), told(8, Some("The agent said no answer."))];
        let pending = composer.arrange(Some(&[]), cx);
        pending.into_iter().filter_map(|p| p.waits).map(|w| (w.says, w.failed, w.removable)).collect::<Vec<_>>()
    });
    assert_eq!(waits.len(), 2, "{waits:?}");
    let (first, second) = (&waits[0], &waits[1]);
    assert!(first.0.contains("Claude"), "it says who holds it up: {first:?}");
    assert_eq!((first.1, first.2), (false, true), "and it can be taken away");
    let said = "Not delivered. The agent said no answer.";
    assert_eq!((second.0.as_str(), second.1, second.2), (said, true, true), "in the words of the tray");
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_chosen_model_and_account_show_at_once_and_say_when_a_running_turn_takes_them(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-chosen-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let work = agentmind::accounts::add(&data, Agent::Claude).unwrap().id;
    is_of(&data, Agent::Claude, &work, "Ana Lee");
    let session = Session {
        agent: Some(Agent::Claude),
        folder: Some("/none/shop".into()),
        account: Some(Login::default()),
        model: Some("Opus 5.6".into()),
        ..Session::default()
    };
    let (composer, cx) = resting(&data, session, cx);
    let shown = |composer: &Composer| {
        let (session, when) = composer.chosen().unwrap();
        let account = session.account.clone().and_then(|login| login.id);
        (session.model.clone(), account, when)
    };
    composer.update(cx, |composer, cx| {
        let had = shown(composer);
        let opus = Model { id: "opus-5".into(), name: "Opus 5".into(), ..Model::default() };
        let session = composer.session.clone().unwrap();
        composer.shared.drafts().choose(&session, Picked { model: Some(opus), effort: None });
        composer.switch_to(Some(work.clone()), cx);
        composer.asking_other = Task::ready(());
        assert_eq!(shown(composer), (Some("Opus 5".into()), Some(work.clone()), [None, None]), "at rest, at once");
        composer.session = Some(Arc::new(Session { state: State::Working, ..(*session).clone() }));
        let (.., [holds, done]) = shown(composer);
        assert!(holds.is_some_and(|holds| holds.starts_with("from ")), "not claimed for the running turn");
        assert_eq!(done.as_deref(), Some("when Claude is done"));
        composer.session = Some(session.clone());
        composer.switch_to(None, cx);
        composer.shared.drafts().drop_model(&session.id);
        assert_eq!(shown(composer), had, "taken back");
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn switch_now_goes_on_only_where_the_stopped_turn_left_something(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-switch-left-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let work = agentmind::accounts::add(&data, Agent::Claude).unwrap().id;
    is_of(&data, Agent::Claude, &work, "Ana Lee");
    let session = Session { agent: Some(Agent::Claude), account: Some(Login::default()), ..Session::default() };
    let (composer, cx) = resting(&data, session, cx);
    // How often words went out. A start that failed leaves no row behind, so only this says it afterwards.
    let went = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = went.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, did: &Did, _| count.set(count.get() + usize::from(matches!(did, Did::Left))))
            .detach()
    });
    // What the chosen one got once the turn was over, with what the stop said and what the record says.
    let switch = |chosen: &dyn Fn(&mut Composer, &mut Context<Composer>),
                  said: Stopped,
                  paused: Option<Paused>,
                  composer: &mut Composer,
                  window: &mut Window,
                  cx: &mut Context<Composer>| {
        let rests = Session { paused: None, ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.show(Arc::new(Session { state: State::Working, ..rests.clone() }), window, cx);
        chosen(composer, cx);
        composer.asking_other = Task::ready(());
        composer.switch_now(window, cx);
        assert!(composer.is_switching());
        // The stop answers before the record says that the turn is over.
        composer.stopped(said, window, cx);
        assert!(composer.is_switching(), "the turn still runs");
        composer.show(Arc::new(Session { paused, ..rests }), window, cx);
        composer.starting().is_some()
    };
    let account = |composer: &mut Composer, cx: &mut Context<Composer>| composer.switch_to(Some(work.clone()), cx);
    let agent = |composer: &mut Composer, cx: &mut Context<Composer>| composer.switch_agent(Agent::Codex, cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.seen = true; // Somebody looks at the page, so no toast says that nothing started.
        assert!(!switch(&account, Stopped::Over, None, composer, window, cx), "the turn had ended by itself");
        assert!(!composer.is_switching(), "nothing waits for it any more");
        assert_eq!(composer.other().and_then(|other| other.account), Some(work.clone()), "it stays chosen");
        // The moment in between: the turn was cut off, and its pause is not in the record yet.
        assert!(switch(&account, Stopped::Cut, None, composer, window, cx), "the stop says that it cut it off");
    });
    // Without a session of its own nothing starts, and who was chosen still is.
    cx.run_until_parked();
    // The same for another agent, whose stop cannot say what it did: then the record has a few seconds to say it.
    composer.update_in(cx, |composer, window, cx| {
        assert!(!switch(&agent, Stopped::Unsure, None, composer, window, cx), "nobody says yet how it ended");
        assert!(composer.is_switching(), "it waits for the record");
        assert_eq!(composer.other().map(|other| other.agent), Some(Agent::Codex), "it stays chosen");
    });
    cx.executor().advance_clock(other::WRITTEN);
    composer.update(cx, |composer, _| {
        assert_eq!(went.get(), 2, "no pause came, so it counts as cut off");
        assert!(!composer.is_switching());
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn switch_now_waits_for_the_stopped_turn_and_never_goes_against_a_later_choice(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-switch-now-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let work = agentmind::accounts::add(&data, Agent::Claude).unwrap().id;
    is_of(&data, Agent::Claude, &work, "Ana Lee");
    let session = Session { agent: Some(Agent::Claude), account: Some(Login::default()), ..Session::default() };
    let (composer, cx) = resting(&data, session, cx);
    composer.update_in(cx, |composer, window, cx| {
        let working = Session { state: State::Working, ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.show(Arc::new(working.clone()), window, cx);
        composer.switch_to(Some(work.clone()), cx);
        composer.asking_other = Task::ready(());
        composer.switch_now(window, cx);
        assert!(composer.is_switching());
        composer.show(Arc::new(working.clone()), window, cx);
        assert!(composer.is_switching(), "while the turn runs");
        composer.stopped(Stopped::Cut, window, cx);
        assert!(composer.is_switching(), "the record does not say yet that the turn is over");
        composer.take_other(None, cx);
        composer.show(Arc::new(Session { state: State::Ready, ..working }), window, cx);
        assert!(!composer.is_switching() && composer.starting().is_none(), "the person chose otherwise since");
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_long_queue_builds_only_the_rows_near_what_shows(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-long-queue-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    composer.update(cx, |composer, cx| {
        let works = Session {
            state: State::Working,
            joins: true,
            agent: Some(Agent::Codex),
            ..Session::clone(composer.session.as_ref().unwrap())
        };
        composer.session = Some(Arc::new(works));
        composer.queue = (0..300)
            .map(|id| Followup {
                id,
                text: format!("text {id}"),
                editable: true,
                at: Some(now()),
                ..Followup::default()
            })
            .collect();
        cx.notify();
    });
    let built = |cx: &mut VisualTestContext| {
        composer.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, _| window.find_all("send-now").len())
    };
    built(cx);
    let near = built(cx);
    assert!((1..30).contains(&near), "{near} rows built");
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn the_keys_paste_a_long_text_above_the_words_and_take_it_back(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-tile-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let tiles = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.find_all("pasted").len())
    };
    composer.update_in(cx, |composer, window, cx| {
        composer.input.update(cx, |input, cx| input.set_value("Why?", window, cx));
        composer.focus(window, cx);
    });
    assert_eq!(tiles(cx), 0);
    // The clipboard of the test window, not that of this computer.
    cx.write_to_clipboard(ClipboardItem::new_string("made up ".repeat(5000)));
    cx.dispatch_action(gpui_kit::component::input::Paste);
    assert_eq!(tiles(cx), 1);
    let draft = composer.update(cx, |composer, _| composer.shared.drafts().text("session:a").to_string());
    assert!(draft.starts_with("Why?\n\nPasted text (made up made up"), "{draft}");
    cx.dispatch_action(gpui_kit::component::input::Undo);
    assert_eq!(tiles(cx), 0);
    composer.update(cx, |composer, cx| assert_eq!(composer.chooser.read(cx).whole(cx), "Why?"));
    let _ = std::fs::remove_dir_all(data);
}

/// After a restart the engine says late which texts are in the queue already. What the person typed meanwhile stays
/// behind the one that comes back, in each open box and in one that opens later (issue 110).
#[gpui_kit::test]
fn a_text_that_comes_back_after_a_restart_stands_before_what_was_typed_meanwhile(cx: &mut TestAppContext) {
    for queued in [false, true] {
        let data = std::env::temp_dir().join(format!("agentmind-back-{queued}-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(gpui_kit::init);
        let key = {
            let mut drafts = shared.drafts();
            drafts.leave("session:a", "go on".into(), Vec::new(), false, Choice::default(), 0);
            let kept = drafts.kept();
            *drafts = kept;
            drafts.unsent()
        };
        let session = Arc::new(Session { id: "session:a".into(), state: State::Working, ..Default::default() });
        let (composer, window) = open_in(&shared, &session, cx);
        composer.update_in(window, |composer, window, cx| composer.focus(window, cx));
        window.simulate_input("typed");
        window.run_until_parked();
        assert_eq!(shared.drafts().text("session:a"), "typed");
        let queued_keys = if queued { key } else { Vec::new() };
        window.update(|_, cx| shared.come_back(&queued_keys, cx));
        window.run_until_parked();
        window.simulate_input("!");
        window.run_until_parked();
        let want = if queued { "typed!" } else { "go on\n\ntyped!" };
        let shown = |composer: &Entity<Composer>, window: &mut VisualTestContext| {
            composer.update(window, |composer, cx| composer.input.read(cx).value().to_string())
        };
        assert_eq!((shown(&composer, window), shared.drafts().text("session:a")), (want.into(), want), "{queued}");
        let (later, window) = open_in(&shared, &session, cx);
        assert_eq!(shown(&later, window), want, "{queued}");
        std::fs::remove_dir_all(data).unwrap();
    }
}

fn open_in<'a>(
    shared: &Shared,
    session: &Arc<Session>,
    cx: &'a mut TestAppContext,
) -> (Entity<Composer>, &'a mut VisualTestContext) {
    let (shared, session) = (shared.clone(), session.clone());
    cx.add_window_view(move |window, cx| {
        let mut composer = Composer::new(shared, window, cx);
        composer.show(session, window, cx);
        composer
    })
}

/// Issue 133: a row that the running turn cannot take has "Stop and send", only where the stop reaches the turn and the
/// session takes the follow-up after it, and only for what the person wrote.
#[gpui_kit::test]
fn stop_and_send_stands_only_where_the_session_takes_it_after_the_stop(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-stop-send-rows-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let row =
        |id: i64| Followup { id, text: format!("text {id}"), editable: true, at: Some(now()), ..Followup::default() };
    let told =
        Followup { from: Some("Cart (session)".into()), by: Some("Cart (session:c-1) in shop".into()), ..row(3) };
    let mut buttons = |session: Session, turn: Option<&str>| {
        composer.update(cx, |composer, cx| {
            composer.session = Some(Arc::new(Session { state: State::Working, stops: true, ..session }));
            composer.works(turn.map(String::from), false, cx);
            composer.queue = vec![row(1), row(2), told.clone()];
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, _| (window.find_all("stop-and-send").len(), window.find_all("send-now").len()))
    };
    let closed = Session { agent: Some(Agent::Claude), closed: true, ..Session::default() };
    assert_eq!(buttons(closed.clone(), Some("t")), (2, 0), "not for the words of an agent");
    assert_eq!(buttons(closed.clone(), None), (0, 0), "no stop reaches a turn without a name");
    assert_eq!(buttons(Session { joins: true, ..closed.clone() }, Some("t")), (0, 2), "the turn takes them");
    let open = Session { agent: Some(Agent::Codex), ..Session::default() };
    assert_eq!(buttons(open.clone(), Some("t")), (0, 0), "an open Codex takes nothing after a stop");
    assert_eq!(buttons(Session { ours: true, ..open }, Some("t")), (2, 0), "but one that AgentMind runs does");
    let _ = std::fs::remove_dir_all(data);
}

/// Issue 133: once the stopped turn is over, the follow-up goes first and the others keep their order, whatever the stop
/// said. A stop that failed leaves all as it was, and says why.
#[gpui_kit::test]
fn stop_and_send_puts_it_first_once_the_turn_is_over_and_nothing_after_a_failed_stop(cx: &mut TestAppContext) {
    use agentmind::turns::{self, Why};
    let data = std::env::temp_dir().join(format!("agentmind-stop-send-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let session = Session { agent: Some(Agent::Claude), closed: true, stops: true, ..Session::default() };
    let (composer, cx) = resting(&data, session, cx);
    let backend = composer.read_with(cx, |composer, _| composer.shared.backend.clone());
    let ids: Vec<i64> = ["one", "two", "three"]
        .into_iter()
        .map(|text| backend.send_keyed("session:a", text, &Choice::default(), None).unwrap())
        .collect();
    let (a, b, c) = (ids[0], ids[1], ids[2]);
    let store = || agentmind::store::Store::open(&data.join("graph.db")).unwrap();
    let order = || backend.detail("session:a").unwrap().queue.into_iter().map(|f| f.id).collect::<Vec<_>>();
    let rests = Session::clone(composer.read_with(cx, |composer, _| composer.session.clone().unwrap()).as_ref());
    let works = Session { state: State::Working, ..rests.clone() };
    // The page shows the queue as it is, and the turn runs.
    let runs = |cx: &mut VisualTestContext| {
        let queue = backend.detail("session:a").unwrap().queue;
        composer.update_in(cx, |composer, window, cx| {
            composer.show(Arc::new(works.clone()), window, cx);
            composer.works(Some("t".into()), false, cx);
            composer.queue = queue;
        });
    };

    runs(cx);
    // Nothing of the made-up session can be stopped.
    composer.update_in(cx, |composer, window, cx| composer.stop_and_send(c, window, cx));
    cx.run_until_parked();
    composer.update(cx, |composer, _| {
        assert_eq!(composer.sends_first(), None);
        let said = composer.shared.drafts().problem("session:a").cloned().unwrap_or_default();
        assert!(said.starts_with(NOT_STOPPED), "{said}");
    });
    assert_eq!(order(), [a, b, c], "a failed stop sends nothing and moves nothing");

    let send = |id: i64,
                said: Stopped,
                paused: Option<Paused>,
                composer: &mut Composer,
                window: &mut Window,
                cx: &mut Context<Composer>| {
        composer.goes_on_as = Some(other::Switch { next: other::After::Send(id), said: None });
        composer.stopped(said, window, cx);
        assert_eq!(composer.sends_first(), Some(id), "the turn still runs");
        composer.show(Arc::new(Session { paused, ..rests.clone() }), window, cx);
    };
    runs(cx);
    turns::stops(&store().conn, "a", Why::Stopped).unwrap();
    composer.update_in(cx, |composer, window, cx| send(c, Stopped::Cut, Some(Paused::Stopped), composer, window, cx));
    cx.run_until_parked();
    assert_eq!(order(), [c, a, b], "cut off");
    assert!(turns::went_on(&store().conn, "a").unwrap(), "the stop holds back none of them");

    runs(cx);
    composer.update_in(cx, |composer, window, cx| send(b, Stopped::Over, None, composer, window, cx));
    cx.run_until_parked();
    assert_eq!(order(), [b, c, a], "the turn had ended by itself, and the session rests");

    // Where its agent alone says how the turn ended, the record has its moment, as after "Switch now".
    runs(cx);
    composer.update_in(cx, |composer, window, cx| send(a, Stopped::Unsure, None, composer, window, cx));
    cx.run_until_parked();
    assert_eq!(order(), [b, c, a], "nobody says yet how it ended");
    cx.executor().advance_clock(other::WRITTEN);
    cx.run_until_parked();
    assert_eq!(order(), [a, b, c]);
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_session_whose_folder_is_gone_offers_archive_in_place_of_the_box(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-folder-gone-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let archived = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = archived.clone();
    let _watch = cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, did: &Did, _| {
            count.set(count.get() + usize::from(matches!(did, Did::Archive)))
        })
    });
    composer.update(cx, |composer, cx| {
        let gone = Session {
            state: State::Closed,
            agent: Some(Agent::Codex),
            folder: Some("/none/shop".into()),
            blocked: Some(Blocked::FolderGone.to_string()),
            ..Session::clone(composer.session.as_ref().unwrap())
        };
        composer.session = Some(Arc::new(gone));
        cx.notify();
    });
    cx.run_until_parked();
    let (controls, archive) = cx.update(|window, cx| {
        window.render_frame(cx);
        let controls = ["send", "mode", "known"].map(|control| window.find_all(control).len());
        (controls, window.find_all("archive").len())
    });
    assert_eq!((controls, archive), ([0, 0, 0], 1), "one sentence and Archive, and no box");
    cx.update(|window, cx| window.click("archive", cx));
    cx.run_until_parked();
    assert_eq!(archived.get(), 1);
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn enter_on_the_empty_box_sends_the_last_message_of_the_person_that_only_the_work_holds_back(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-again-{}", std::process::id()));
    let (composer, cx) = resting(&data, Session::default(), cx);
    let waits = |id: i64, from: Option<&str>| Followup {
        id,
        text: format!("text {id}"),
        editable: true,
        from: from.map(Into::into),
        at: Some(now()),
        ..Followup::default()
    };
    composer.update(cx, |composer, cx| {
        let works = Session {
            state: State::Working,
            joins: true,
            agent: Some(Agent::Codex),
            ..Session::clone(composer.session.as_ref().unwrap())
        };
        composer.session = Some(Arc::new(works));
        composer.queue = vec![waits(7, None), waits(8, None), waits(9, Some("session:other"))];
        cx.notify();
    });
    cx.run_until_parked();
    composer.update_in(cx, |composer, window, cx| {
        assert!(composer.again, "the empty box says so");
        // The press that put the message there, and a key that is held, send nothing.
        composer.left_at = Some(std::time::Instant::now());
        composer.pressed_enter(window, cx);
        assert_eq!(composer.pressed, -1);
        composer.left_at = None;
        composer.enter_held = true;
        composer.pressed_enter(window, cx);
        assert_eq!(composer.pressed, -1);
        // What another session sent is never taken.
        composer.enter_held = false;
        composer.pressed_enter(window, cx);
        assert_eq!(composer.pressed, 8);
        // Where something else holds it back, Enter sends nothing.
        (composer.busy, composer.pressed) = (Vec::new(), -1);
        let paused = Session { paused: Some(Paused::Stopped), ..Session::clone(composer.session.as_ref().unwrap()) };
        composer.session = Some(Arc::new(paused));
        composer.pressed_enter(window, cx);
        assert_eq!(composer.pressed, -1);
    });
    let _ = std::fs::remove_dir_all(data);
}

#[gpui_kit::test]
fn a_session_whose_folder_is_gone_still_shows_what_waits_and_the_draft(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-gone-kept-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let picture = agentmind::pictures::keep(&data, png.get_ref().as_slice()).unwrap().unwrap();
    let (composer, cx) = resting(&data, Session::default(), cx);
    composer.update_in(cx, |composer, window, cx| {
        let draft = agentmind_desktop::pictures::with("A half written thought", &[picture]);
        composer.shared.drafts().write("session:a", draft);
        composer.fill(window, cx);
        assert!(composer.chooser.read(cx).has_pictures());
        let gone = Session {
            state: State::Closed,
            agent: Some(Agent::Codex),
            folder: Some("/none/shop".into()),
            blocked: Some(Blocked::FolderGone.to_string()),
            ..Session::clone(composer.session.as_ref().unwrap())
        };
        composer.session = Some(Arc::new(gone));
        composer.queue = vec![Followup { id: 7, text: "waits".into(), editable: true, ..Followup::default() }];
        cx.notify();
    });
    cx.run_until_parked();
    let count = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all(id).len()
        })
    };
    assert_eq!([count(cx, "remove"), count(cx, "edit"), count(cx, "kept-draft")], [1, 0, 1]);
    cx.update(|window, cx| window.click("remove-draft", cx));
    cx.run_until_parked();
    assert_eq!(count(cx, "kept-draft"), 0);
    composer.update(cx, |composer, cx| {
        assert!(!composer.chooser.read(cx).has_pictures(), "the picture went with the text");
        assert_eq!(composer.shared.drafts().text("session:a"), "");
    });
    let _ = std::fs::remove_dir_all(data);
}
