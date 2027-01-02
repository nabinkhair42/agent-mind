use super::*;
use crate::app::{Choice, Given, Mode, Model, Modes, Pick, QUOTED};
use crate::graph::{Session, State};
use crate::kept::tests::session;
use crate::task::Picked;

#[test]
fn a_draft_keeps_its_pictures_over_a_restart_and_the_conversation_finds_it_by_its_words() {
    let copy = [format!("/home/me/.agentmind/pictures/agentmind-{}.png", "0".repeat(32))];
    let text = crate::pictures::with("Why?", &copy);
    let mut drafts = Drafts::default();
    drafts.write("a", text.clone());
    drafts
        .edits
        .insert("b".into(), Edit { followup: 1, whole: "Look".into(), was: "Look".into(), now: "Look here".into() });
    drafts.add_later("b", &crate::pictures::with("", &copy));
    assert_eq!((drafts.edits["b"].now.clone(), drafts.text("b")), (crate::pictures::with("Look here", &copy), ""));
    assert_eq!(drafts.kept().text("a"), text);
    assert_eq!(
        [&*plain(&text), &*plain("[Picture]\nWhy?"), &*plain(&crate::pictures::with("", &copy))],
        ["Why?", "Why?", ""]
    );
    // A session that the sentence names is told below the pictures, and changing the follow-up shows both again.
    let below = format!("{text}\n\n@Cart\n{QUOTED}\n> session: b");
    assert_eq!(drafts.sentence(&below), text);
}

#[test]
fn every_draft_keeps_its_pictures_from_being_cleaned_up() {
    let data = std::env::temp_dir().join(format!("agentmind-draft-files-{}", std::process::id()));
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(2, 2).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let keep = || agentmind_engine::pictures::keep(&data, &png.get_ref()[..]).unwrap().unwrap();
    let old = SystemTime::now() - std::time::Duration::from_secs(60 * 24 * 60 * 60);
    // A wish, the prompt box of a session, New task, the Side chat, an earlier message that is being changed, and the
    // draft that one of those took the place of. The last copy belongs to nothing any more and may go.
    let keys = [format!("a{WISH}"), "a".into(), "new-task".into(), format!("a{ASIDE}"), "a edit 7".into()];
    let copies: Vec<String> = (0..keys.len() + 2).map(|_| keep()).collect();
    for copy in &copies {
        std::fs::File::options().write(true).open(copy).unwrap().set_modified(old).unwrap();
    }
    let with = |copy: &String| crate::pictures::with("Look", std::slice::from_ref(copy));
    let mut drafts = Drafts::default();
    for (key, copy) in keys.iter().zip(&copies) {
        drafts.write(key, with(copy));
    }
    drafts.write("b", with(&copies[keys.len()]));
    drafts.set_aside("b", String::new(), 1);
    drafts.keep_files_of_drafts(&data);
    let changed = |copy: &String| std::fs::metadata(copy).unwrap().modified().unwrap();
    let kept: Vec<bool> = copies.iter().map(|copy| changed(copy) > old).collect();
    assert_eq!(kept, [vec![true; keys.len() + 1], vec![false]].concat());
    let _ = std::fs::remove_dir_all(data);
}

/// The numbers that these tests use. One that is not in the queue was sent.
const SENT: [i64; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9];

fn row(id: i64, text: &str) -> Followup {
    Followup { id, text: text.into(), editable: true, at: Some(0), ..Followup::default() }
}

fn asked(all: &[(i64, &str)]) -> Vec<Asked> {
    all.iter().map(|(key, text)| (*key, plain(text), None)).collect()
}

fn at(
    drafts: &mut Drafts,
    state: State,
    queue: &[Followup],
    said: &[(i64, &str)],
    now: i64,
) -> (Vec<String>, Vec<String>) {
    let (session, asked) = (session("s", 0, state), asked(said));
    let known = drafts.known("s");
    let (tray, pending) =
        drafts.look(&Look { session: &session, sent: &SENT, queue, known, asked: Some(&asked), today: "", now });
    (tray.into_iter().map(|f| f.text).collect(), pending.into_iter().map(|p| p.text).collect())
}

/// As a restart gives them back when the queue has none of them.
fn restarted(drafts: &Drafts) -> Drafts {
    let mut back = drafts.kept();
    back.come_back(&[]);
    back
}

/// As the engine saves the text that left the box with `text`.
fn keyed(drafts: &Drafts, id: i64, text: &str) -> Followup {
    let key = drafts.sent["s"].iter().find(|s| s.text == text).map(|s| s.key.clone());
    Followup { key, ..row(id, text) }
}

fn texts(tray: &[&str], said: &[&str]) -> (Vec<String>, Vec<String>) {
    let own = |all: &[&str]| all.iter().map(|text| text.to_string()).collect();
    (own(tray), own(said))
}

#[test]
fn a_chosen_model_holds_until_the_record_shows_it() {
    let model = |id: &str| Model {
        id: id.into(),
        name: id.to_uppercase(),
        efforts: vec!["low".into(), "high".into()],
        effort: None,
    };
    let picked = |id: &str| Picked { model: Some(model(id)), effort: Some("high".into()) };
    let with = |id: &str, state| Session {
        model: Some(id.to_uppercase()),
        model_id: Some(id.into()),
        effort: Some("high".into()),
        ..session("s", 0, state)
    };
    let look = |drafts: &mut Drafts, session: &Session, queue: &[Followup], now| {
        let known = drafts.known("s");
        drafts.look(&Look { session, sent: &SENT, queue, known, asked: Some(&asked(&[(4, "go on")])), today: "", now });
        drafts.chosen("s").map(|picked| picked.model.unwrap().id)
    };
    let old = with("old", State::Ready);
    let mut drafts = Drafts::default();
    drafts.choose(&old, picked("old"));
    assert_eq!(drafts.chosen("s"), None, "it works with that already");
    drafts.choose(&old, picked("new"));
    assert_eq!(
        serde_json::from_value::<Drafts>(serde_json::to_value(drafts.kept()).unwrap()).unwrap().chosen("s"),
        Some(picked("new")),
        "a restart"
    );
    let short = |drafts: &Drafts, list: Reply<Vec<Model>>| {
        drafts.unusable("s", Some(&list), None).map(|notice| notice.short).unwrap_or_default()
    };
    let weaker = Model { efforts: vec!["low".into()], ..model("new") };
    assert_eq!(
        [Ok(vec![model("new")]), Ok(vec![weaker]), Ok(vec![]), Err("Offline.".into())].map(|list| short(&drafts, list)),
        ["", "NEW does not offer High now", "NEW is not offered now", "NEW cannot be used now"]
    );
    assert_eq!(drafts.unusable("s", None, None), None, "nobody knows yet");
    assert_eq!(look(&mut drafts, &old, &[], 0).as_deref(), Some("new"), "only the person takes it back");

    // Once a text left with it, the next ones follow, whatever can be chosen then.
    drafts.leave("s", "next".into(), Vec::new(), false, picked("new").choice(), 0);
    assert_eq!(drafts.next("s").unwrap().1.choice, picked("new").choice());
    look(&mut drafts, &old, &[], 0);
    assert_eq!(short(&drafts, Ok(vec![])), "");
    drafts.queued("s", 7, "next");
    assert_eq!(look(&mut drafts, &old, &[row(7, "next")], 300).as_deref(), Some("new"));
    drafts.choose(&old, picked("old"));
    assert_eq!(drafts.chosen("s"), Some(picked("old")), "what waits changes the session before the next one");
    drafts.choose(&old, picked("new"));
    look(&mut drafts, &old, &[row(7, "next")], 300);
    assert_eq!(look(&mut drafts, &old, &[], 301).as_deref(), Some("new"), "the record has no answer yet");
    let mut answered = drafts.clone();
    assert_eq!(look(&mut answered, &with("new", State::Working), &[], 422), None);
    assert_eq!(look(&mut drafts, &old, &[], 500), None, "its agent did not say which it was");

    // An older one that failed does not keep the choice.
    let older = Followup { failed: Some("no".into()), ..row(1, "older") };
    drafts.choose(&old, picked("new"));
    drafts.leave("s", "next".into(), Vec::new(), false, picked("new").choice(), 0);
    drafts.queued("s", 9, "next");
    look(&mut drafts, &old, &[older.clone(), row(9, "next")], 1);
    look(&mut drafts, &old, std::slice::from_ref(&older), 300);
    look(&mut drafts, &with("new", State::Working), &[older], 422);
    assert_eq!(drafts.chosen("s"), None);

    drafts.choose(&old, picked("new"));
    drafts.leave("s", "one".into(), Vec::new(), false, picked("new").choice(), 0);
    drafts.queued("s", 8, "one");
    look(&mut drafts, &old, &[row(8, "one")], 1);
    look(&mut drafts, &old, &[Followup { failed: Some("no".into()), ..row(8, "one") }], 2);
    assert_eq!(
        (drafts.chosen("s"), short(&drafts, Ok(vec![]))),
        (Some(picked("new")), "NEW is not offered now".into())
    );
}

#[test]
fn the_same_model_of_another_provider_is_a_choice() {
    let of = |provider: &str| Picked {
        model: Some(Model { id: format!("{provider}/glm-6"), name: format!("GLM 6 ({provider})"), ..Model::default() }),
        effort: None,
    };
    let with =
        |id: &str| Session { model: Some("GLM 6".into()), model_id: Some(id.into()), ..session("s", 0, State::Ready) };
    let look = |drafts: &mut Drafts, queue: &[Followup], now| {
        let session = with("near/glm-6");
        let known = drafts.known("s");
        drafts.look(&Look { session: &session, sent: &SENT, queue, known, asked: None, today: "", now });
        drafts.chosen("s")
    };
    let mut drafts = Drafts::default();
    for (record, picked, kept) in [("near/glm-6", "far", true), ("near/glm-6", "near", false), ("glm-6", "near", true)]
    {
        drafts.choose(&with(record), of(picked));
        assert_eq!(drafts.chosen("s").is_some(), kept, "{record} and {picked}");
    }
    drafts.choose(&with("near/glm-6"), of("far"));
    drafts.leave("s", "next".into(), Vec::new(), false, of("far").choice(), 0);
    drafts.queued("s", 7, "next");
    look(&mut drafts, &[row(7, "next")], 1);
    let failed = Followup { failed: Some("no".into()), ..row(7, "next") };
    assert_eq!(look(&mut drafts, &[failed], 2), Some(of("far")), "nothing went out with it");
}

#[test]
fn a_model_that_left_together_with_a_mode_is_settled_too() {
    let picked = Picked { model: Some(Model { id: "new".into(), ..Model::default() }), effort: None };
    let mut drafts = Drafts::default();
    drafts.choose(&session("s", 0, State::Ready), picked.clone());
    let choice = Choice { mode: Some("plan".into()), ..picked.choice() };
    drafts.leave("s", "next".into(), Vec::new(), false, choice, 0);
    at(&mut drafts, State::Ready, &[], &[], 1);
    assert!(!drafts.follow("s", Vec::new()), "the text is on its way with it");
    drafts.queued("s", 7, "next");
    for now in [2, 20, 500] {
        at(&mut drafts, State::Ready, &[], &[], now);
    }
    assert_eq!(drafts.chosen("s"), None);
}

fn is(now: &Mode, at_once: bool) -> Modes {
    Modes { now: Some(now.clone()), at_once, ..Modes::default() }
}

#[test]
fn a_chosen_mode_holds_until_the_session_is_in_it() {
    let mode = |id: &str| Mode { id: id.into(), ..Mode::default() };
    let ask = mode("default");
    let plan = mode("plan");
    let free = session("s", 0, State::Ready);
    let can = |all: &[&Mode]| Modes {
        now: Some(ask.clone()),
        all: all.iter().map(|mode| (*mode).clone()).collect(),
        ..Modes::default()
    };
    let look = |drafts: &mut Drafts, queue: &[Followup], now| {
        let known = drafts.known("s");
        drafts.look(&Look {
            session: &free,
            sent: &SENT,
            queue,
            known,
            asked: Some(&asked(&[(4, "go on")])),
            today: "",
            now,
        });
        drafts.mode("s").map(|mode| mode.id)
    };
    // The turn that began with it is in it, before the record says so and while the next text waits with the same one.
    let mut went = Drafts::default();
    went.choose_mode("s", plan.clone());
    for id in [7, 8] {
        let planned = Choice { mode: Some("plan".into()), ..Choice::default() };
        went.leave("s", format!("text {id}"), Vec::new(), false, planned, 0);
        went.queued("s", id, &format!("text {id}"));
    }
    look(&mut went, &[row(7, "text 7"), row(8, "text 8")], 1);
    assert_eq!(went.turned("s"), None, "both still wait");
    look(&mut went, &[Followup { sending: true, ..row(7, "text 7") }, row(8, "text 8")], 2);
    assert_eq!(went.turned("s"), Some("plan"));
    look(&mut went, &[row(8, "text 8")], 3);
    assert_eq!(went.turned("s"), Some("plan"));
    went.is_in("s", &is(&plan, false));
    assert_eq!((went.turned("s"), went.mode("s")), (None, None), "the record says it, so nobody asks again");

    let mut drafts = Drafts::default();
    drafts.choose_mode("s", ask.clone());
    drafts.is_in("s", &is(&ask, false));
    assert_eq!(drafts.mode("s"), None, "it is in that already");
    drafts.choose_mode("s", plan.clone());
    let gone = |drafts: &Drafts, all: &[&Mode]| drafts.unusable("s", None, Some(&can(all))).is_some();
    assert_eq!((gone(&drafts, &[&plan]), gone(&drafts, &[])), (false, true));
    assert_eq!(look(&mut drafts, &[], 0).as_deref(), Some("plan"), "only the person takes it back");
    let choice = Choice { mode: Some("plan".into()), ..Choice::default() };
    let leaves = |drafts: &mut Drafts, id| {
        drafts.leave("s", "next".into(), Vec::new(), false, choice.clone(), 0);
        drafts.queued("s", id, "next");
        look(drafts, &[row(id, "next")], 1)
    };
    // Then the session has begun with it, and can be too busy to take another.
    assert_eq!(leaves(&mut drafts, 7).as_deref(), Some("plan"));
    assert_eq!(look(&mut drafts, &[], 2).as_deref(), Some("plan"));
    let mut late = drafts.clone();
    drafts.is_in("s", &is(&ask, false));
    assert_eq!(look(&mut drafts, &[], 3).as_deref(), Some("plan"));
    drafts.is_in("s", &is(&plan, false));
    assert_eq!(look(&mut drafts, &[], 3), None);
    assert_eq!(look(&mut late, &[], 500), None, "nothing says which it is in");
    // Once the first one is no longer on its way, whose turn went in the mode.
    look(&mut drafts, &[], 200);
    drafts.choose_mode("s", plan.clone());
    leaves(&mut drafts, 8);
    look(&mut drafts, &[Followup { failed: Some("no".into()), ..row(8, "next") }], 2);
    assert_eq!((drafts.mode("s"), gone(&drafts, &[])), (Some(plan.clone()), true));
    // After a restart the person is asked again before nothing is checked.
    assert_eq!(drafts.kept().mode("s"), Some(plan));
    drafts.choose_mode("s", mode("bypassPermissions"));
    assert!(drafts.mode("s").is_some() && drafts.kept().mode("s").is_none());
}

/// The record lacks for some seconds that a turn without checks began, and the person wants the next text to ask again.
#[test]
fn a_text_never_gets_more_rights_than_the_person_chose_for_it() {
    let mode = |id: &str| Mode { id: id.into(), ..Mode::default() };
    let (read, full) = (mode("read-only"), mode("full-access"));
    let works = session("s", 0, State::Working);
    let look = |drafts: &mut Drafts, queue: &[Followup], now| {
        let known = drafts.known("s");
        drafts.look(&Look { session: &works, sent: &SENT, queue, known, asked: Some(&[]), today: "", now });
    };
    let sends = |drafts: &mut Drafts, id, text: &str| {
        let choice = Choice { mode: drafts.mode("s").map(|mode| mode.id), ..Choice::default() };
        drafts.leave("s", text.into(), Vec::new(), false, choice, 0);
        drafts.queued("s", id, text);
    };
    let taken = [Followup { sending: true, ..row(7, "go") }];
    let mut waits = Drafts::default();
    waits.choose_mode("s", full.clone());
    sends(&mut waits, 7, "go");
    let mut runs = waits.clone();
    look(&mut waits, &[row(7, "go")], 1);
    look(&mut runs, &taken, 1);
    assert_eq!([waits.turned("s"), runs.turned("s")], [None, Some("full-access")]);
    for mut drafts in [waits, runs.clone()] {
        drafts.choose_mode("s", read.clone());
        // An old answer says that the session is in it already.
        drafts.is_in("s", &is(&read, false));
        assert_eq!(drafts.next("s").map(|(_, next)| next.choice), None);
        assert_eq!(drafts.mode("s"), Some(read.clone()), "the next text has to bring it");
        // Nor does the answer that shows the turn before it.
        look(&mut drafts, &taken, 2);
        drafts.is_in("s", &is(&full, false));
        assert_eq!((drafts.turned("s"), drafts.mode("s")), (None, Some(read.clone())));
    }
    // Who takes the choice back sees what the next text gets.
    runs.drop_mode("s");
    assert_eq!((runs.mode("s"), runs.mode_then("s")), (None, Some("full-access")));
    // It failed, so the session never was in it.
    look(&mut runs, &[Followup { failed: Some("no".into()), ..row(7, "go") }], 3);
    assert_eq!((runs.turned("s"), runs.mode_then("s")), (None, None));
    // The same for a text that another device wrote, or this one before a restart.
    let mut theirs = Drafts::default();
    let choice = Choice { mode: Some("full-access".into()), ..Choice::default() };
    look(&mut theirs, &[Followup { choice: choice.clone(), ..row(7, "go") }], 1);
    theirs.choose_mode("s", read.clone());
    theirs.is_in("s", &is(&read, false));
    assert_eq!((theirs.mode_then("s"), theirs.mode("s")), (Some("full-access"), Some(read.clone())));
    look(&mut theirs, &[Followup { choice, sending: true, ..row(7, "go") }], 2);
    assert_eq!(theirs.turned("s"), Some("full-access"));
    // Where a change holds at once, the program itself knows best.
    let mut at_once = Drafts::default();
    at_once.choose_mode("s", full);
    sends(&mut at_once, 7, "go");
    look(&mut at_once, &taken, 1);
    at_once.is_in("s", &is(&read, true));
    assert_eq!(at_once.turned("s"), None);
    at_once.choose_mode("s", read.clone());
    at_once.is_in("s", &Modes { for_turn: true, ..is(&read, true) });
    assert_eq!(at_once.mode("s"), Some(read), "the next message has to bring it, because it ends with the turn");
}

#[test]
fn what_another_device_chose_takes_the_place_of_the_choice_here_and_goes_with_it() {
    let (mode, model) = (
        |id: &str| Pick::Mode(Mode { id: id.into(), ..Mode::default() }),
        |id: &str| Pick::Model(Model { id: id.into(), name: id.into(), ..Model::default() }, None),
    );
    let now = |drafts: &Drafts| {
        (drafts.chosen("s").map(|picked| picked.model.unwrap().id), drafts.mode("s").map(|mode| mode.id))
    };
    let ids = |model: &str, mode: &str| (Some(model.to_string()), Some(mode.to_string()));
    let mut drafts = Drafts::default();
    let opus = Picked { model: Some(Model { id: "opus".into(), ..Model::default() }), effort: None };
    drafts.choose(&session("s", 0, State::Ready), opus.clone());
    let told = std::mem::take(&mut drafts.picks);
    assert!(matches!(told.as_slice(), [(id, pick, true)] if id == "s" && pick.is(&model("opus"))));
    assert!(!drafts.follow("s", vec![model("opus")]), "it comes back");
    assert!(drafts.follow("s", vec![model("sonnet"), mode("bypassPermissions")]));
    assert_eq!(now(&drafts), ids("sonnet", "bypassPermissions"));
    let all = vec![Mode { id: "bypassPermissions".into(), about: "Said here".into(), ..Mode::default() }];
    let modes = Modes { all, ..Modes::default() };
    assert_eq!(drafts.unusable("s", None, Some(&modes)), None, "in other words it is the same");
    assert!(drafts.kept().mode("s").is_none(), "nor is that one kept over a restart");
    assert!(drafts.follow("s", Vec::new()));
    assert_eq!((now(&drafts), drafts.picks.len()), ((None, None), 0), "nobody is told what they said");

    // A text left with it, so it stays until the session's record is here.
    drafts.choose(&session("s", 0, State::Ready), opus.clone());
    drafts.leave("s", "next".into(), Vec::new(), false, opus.choice(), 0);
    at(&mut drafts, State::Ready, &[], &[], 1);
    assert!(!drafts.follow("s", Vec::new()) && now(&drafts).0.is_some());
}

#[test]
fn a_refused_text_comes_back_before_what_was_typed_since() {
    let mut drafts = Drafts::default();
    drafts.write("s", "one".into());
    drafts.leave("s", "one".into(), Vec::new(), false, Choice::default(), 0);
    assert!(drafts.bring("s"));
    drafts.leave("s", "two".into(), Vec::new(), false, Choice::default(), 0);
    assert!(!drafts.bring("s"), "it goes behind the first");
    assert_eq!(drafts.text("s"), "", "Enter empties the box at once");
    drafts.write("s", "three".into());
    drafts.write("other", "mine".into());
    drafts.came_back("s", "No.".into());
    assert_eq!(
        (drafts.text("s"), drafts.problem("s").unwrap().as_str(), drafts.clone().next("s").is_none()),
        ("one\n\ntwo\n\nthree", "No.", true)
    );
    assert_eq!(
        (drafts.text("other"), drafts.problem("other")),
        ("mine", None),
        "another session has nothing to do with it"
    );
    drafts.reworded("s", "one\n\ntwo\n\nthree");
    assert!(drafts.problem("s").is_some(), "the text is the one that was refused");
    drafts.reworded("s", "one");
    assert!(drafts.problem("s").is_none(), "it was about the longer text");
}

#[test]
fn a_message_to_a_free_session_stands_in_the_conversation_until_the_record_has_it() {
    let mut drafts = Drafts::default();
    let ready =
        |drafts: &mut Drafts, queue: &[Followup], said: &[(i64, &str)], now| at(drafts, State::Ready, queue, said, now);
    drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 0);
    let old = [(5, "go on"), (3, "hello")];
    let old: Vec<_> = old.into_iter().rev().collect();
    assert_eq!(ready(&mut drafts, &[], &old, 0), texts(&[], &["go on"]), "an older message has the same words");
    // It is in the queue already, but its id is not known yet.
    let saved = keyed(&drafts, 7, "go on");
    assert_eq!(ready(&mut drafts, std::slice::from_ref(&saved), &old, 0), texts(&[], &["go on"]));
    drafts.queued("s", 7, "go on");
    assert_eq!(ready(&mut drafts, &[row(7, "go on")], &old, 1), texts(&[], &["go on"]));
    let given = Followup { sending: true, given: Some(Given::NotStarted), ..row(7, "go on") };
    assert_eq!(at(&mut drafts, State::Working, std::slice::from_ref(&given), &old, 60), texts(&[], &["go on"]));
    let new = [&old[..], &[(9, "go on")]].concat();
    assert_eq!(at(&mut drafts, State::Working, &[given], &new, 61), texts(&[], &[]), "never twice");
    assert_eq!((at(&mut drafts, State::Working, &[], &new, 62), drafts.known("s").newest), (texts(&[], &[]), 0));
    drafts.began("new", "go on".into(), Vec::new(), 63);
    let unread = |drafts: &mut Drafts, now| {
        let session = session("new", 0, State::Working);
        let known = drafts.known("new");
        drafts.look(&Look { session: &session, sent: &SENT, queue: &[], known, asked: None, today: "", now }).1.len()
    };
    // Its record can take long, and no words come that never would.
    assert_eq!([64, 100, 190].map(|now| unread(&mut drafts, now)), [1, 1, 0]);
    // A second one with the same words is not the first one.
    drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 63);
    assert_eq!(ready(&mut drafts, &[], &new, 63), texts(&[], &["go on"]));
}

#[test]
fn it_waits_on_the_tray_while_the_agent_is_busy_or_nobody_takes_it() {
    let mut drafts = Drafts::default();
    drafts.leave("s", "one".into(), Vec::new(), false, Choice::default(), 0);
    assert_eq!(at(&mut drafts, State::Working, &[], &[], 0), texts(&["one"], &[]));
    drafts.queued("s", 1, "one");
    assert_eq!(at(&mut drafts, State::Working, &[row(1, "one")], &[], 1), texts(&["one"], &[]));
    // The queue on the screen is older than the next one.
    drafts.leave("s", "two".into(), Vec::new(), false, Choice::default(), 1);
    assert_eq!(
        at(&mut drafts, State::Ready, &[row(1, "one")], &[], 2),
        texts(&["two"], &["one"]),
        "only the first goes out"
    );
    assert_eq!(at(&mut drafts, State::Ready, &[row(1, "one")], &[], 30), texts(&["two"], &["one"]), "it starts slowly");
    drafts.queued("s", 2, "two");
    // It left the queue, and the record does not show it yet.
    assert_eq!(at(&mut drafts, State::Working, &[row(2, "two")], &[], 31), texts(&["two"], &["one"]));
    assert_eq!(
        at(&mut drafts, State::Working, &[row(2, "two")], &[(4, "/one")], 42),
        texts(&["two"], &[]),
        "also with other words, after a while"
    );
    drafts.forget("s", 2);
    assert_eq!(
        at(&mut drafts, State::Working, &[], &[(4, "/one")], 43),
        texts(&[], &[]),
        "a removed one did not go out"
    );
    let failed = Followup { failed: Some("no".into()), ..row(3, "three") };
    assert_eq!(at(&mut drafts, State::Ready, &[failed], &[], 44), texts(&["three"], &[]));
}

#[test]
fn the_same_words_of_somebody_else_do_not_hide_what_still_waits() {
    let mut drafts = Drafts::default();
    drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 0);
    drafts.queued("s", 7, "go on");
    let waits = [row(7, "go on")];
    let (before, after) = ([(4, "hello")], [(4, "hello"), (5, "go on")]);
    assert_eq!(at(&mut drafts, State::Working, &waits, &before, 0), texts(&["go on"], &[]));
    at(&mut drafts, State::Working, &waits, &after, 1);
    assert_eq!(at(&mut drafts, State::Working, &waits, &after, 2), texts(&["go on"], &[]), "the queue was read again");
    let sending = [Followup { sending: true, given: Some(Given::NotStarted), ..row(7, "go on") }];
    assert_eq!(at(&mut drafts, State::Working, &sending, &after, 3), texts(&[], &["go on"]));
    let own = [&after[..], &[(6, "go on")]].concat();
    assert_eq!(at(&mut drafts, State::Working, &sending, &own, 4), texts(&[], &[]));
}

/// With the rows of the queue that the engine found the messages to be (issue 110).
/// Returns the keys of those on their way, which are minus their order at Enter.
fn linked(drafts: &mut Drafts, queue: &[Followup], said: &[(i64, &str, Option<i64>)]) -> Vec<i64> {
    let (session, known) = (session("s", 0, State::Working), drafts.known("s"));
    let asked: Vec<Asked> = said.iter().map(|(key, text, row)| (*key, plain(text), *row)).collect();
    let look = Look { session: &session, sent: &SENT, queue, known, asked: Some(&asked), today: "", now: 1 };
    drafts.look(&look).1.into_iter().map(|p| p.key).collect()
}

#[test]
fn the_message_that_a_row_became_is_the_one_the_engine_found_and_not_one_of_the_same_words() {
    let mut drafts = Drafts::default();
    for (id, text) in [(7, "go on"), (8, "go on"), (9, "and this")] {
        drafts.leave("s", text.into(), Vec::new(), false, Choice::default(), 0);
        drafts.queued("s", id, text);
    }
    let taken = |id| Followup { sending: true, given: Some(Given::NotStarted), ..row(id, "go on") };
    let queue = [taken(7), taken(8), Followup { sending: true, ..row(9, "and this") }];
    assert_eq!(linked(&mut drafts, &queue, &[(1, "go on", Some(8))]), [-1, -3], "the second one went first");
    let other = [(1, "go on", Some(8)), (2, "and this", Some(99))];
    assert_eq!(linked(&mut drafts, &queue, &other), [-1, -3], "the same words that another row became");
    let record = [(1, "go on", Some(8)), (2, "and this", Some(99)), (3, "go on", Some(7)), (4, "and this", Some(9))];
    assert!(linked(&mut drafts, &queue, &record).is_empty());
}

#[test]
fn a_slow_start_does_not_lose_the_first_message() {
    let mut drafts = Drafts::default();
    // Enter was at 0, and the agent took 14 seconds to start.
    drafts.began("s", "go on".into(), Vec::new(), 0);
    assert_eq!(at(&mut drafts, State::Working, &[], &[], 14), texts(&[], &["go on"]));
    let mut changed = drafts.clone();
    assert_eq!(at(&mut drafts, State::Working, &[], &[(1, "go on")], 15), texts(&[], &[]));
    assert_eq!(at(&mut changed, State::Working, &[], &[(1, "$go on")], 15), texts(&[], &[]), "also with other words");
}

#[test]
fn one_for_now_goes_to_the_conversation_and_an_edited_one_stays_on_the_tray() {
    let mut drafts = Drafts::default();
    drafts.leave("s", "now".into(), Vec::new(), true, Choice::default(), 0);
    assert_eq!(
        (drafts.next("s").unwrap().1.now, at(&mut drafts, State::Working, &[], &[], 0)),
        (true, texts(&[], &["now"]))
    );
    drafts.edits.insert("e".into(), Edit { followup: 4, whole: "old".into(), was: "old".into(), now: "new".into() });
    assert!(!drafts.overtaken("e", &[row(4, "old")]));
    assert!(drafts.overtaken("e", &[]) && drafts.edits.is_empty());
    assert_eq!(drafts.text("e"), "new");
    assert!(drafts.problem("e").unwrap().contains("went out with the old words"));
}

#[test]
fn a_change_that_comes_too_late_stays_in_the_box() {
    let edit = |now: &str| Edit { followup: 1, whole: "old".into(), was: "old".into(), now: now.into() };
    assert_eq!(edit("new").overtaken(false, "a draft").0, "new\n\na draft");
    assert_eq!(edit("new").overtaken(true, " ").0, "new");
    // Nothing was changed, so the old words do not come back and cannot go out twice.
    assert_eq!([edit("old ").overtaken(false, "a draft").0, edit("").overtaken(false, "").0], ["a draft", ""]);
}

#[test]
fn a_restart_keeps_the_texts_and_their_chips_but_no_secret() {
    let folder = std::env::temp_dir().join(format!("agentmind-drafts-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut drafts = Drafts::default();
    drafts.named.insert("@src/cart.rs".into(), Named::File("src/cart.rs".into()));
    drafts.named.insert("@Fix".into(), Named::Session { id: "x".into(), about: Some("made up".into()) });
    drafts.leave("s", "in @src/cart.rs".into(), Vec::new(), false, Choice::default(), 0);
    drafts.write("s", "password=zebrafish1".into());
    kept::write(&folder.join(FILE), &drafts.kept()).unwrap();
    let mut back: Drafts = kept::read(&folder.join(FILE));
    std::fs::remove_dir_all(folder).unwrap();
    back.come_back(&[]);
    assert!(back.text("s").starts_with("in @src/cart.rs\n\n") && !back.text("s").contains("zebrafish1"));
    assert_eq!(back.named.keys().collect::<Vec<_>>(), ["@src/cart.rs"], "only what a text names");
    assert!(back.clone().next("s").is_none());
}

#[test]
fn after_a_quit_between_the_queue_and_the_window_a_message_does_not_come_back_to_go_twice() {
    let mut drafts = Drafts::default();
    for text in ["go on", "and this"] {
        drafts.leave("s", text.into(), Vec::new(), false, Choice::default(), 0);
    }
    drafts.write("s", "half a sentence".into());
    let keys: Vec<_> = drafts.sent["s"].iter().map(|s| s.key.clone()).collect();
    assert!(keys[0].len() == 32 && keys[0] != keys[1]);
    // The first one is in the queue, and the window closed before it heard of it.
    let mut back = drafts.kept();
    assert_eq!((back.unsent(), back.text("s")), (keys.clone(), "half a sentence"));
    back.write("s", "typed since".into());
    assert_eq!(back.kept().unsent(), keys, "a second Quit before the answer loses nothing");
    back.come_back(&keys[..1]);
    assert_eq!((back.unsent(), back.text("s")), (vec![], "and this\n\ntyped since"));
}

#[test]
fn a_text_that_comes_back_while_a_follow_up_is_changed_waits_with_the_draft() {
    let mut drafts = Drafts::default();
    drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 0);
    let mut back = drafts.kept();
    back.write("s", "a draft".into());
    let edit = Edit { followup: 7, whole: "one".into(), was: "one".into(), now: "one more".into() };
    back.edits.insert("s".into(), edit);
    back.come_back(&[]);
    assert_eq!((back.edits["s"].now.as_str(), back.text("s")), ("one more", "go on\n\na draft"));
}

#[test]
fn a_row_is_found_by_the_key_of_its_message_before_the_window_hears_that_it_was_saved() {
    let mut drafts = Drafts::default();
    for text in ["go on", "go on"] {
        drafts.leave("s", text.into(), Vec::new(), false, Choice::default(), 0);
    }
    let key = |ix: usize, drafts: &Drafts| Some(drafts.sent["s"][ix].key.clone());
    // The second one reached the queue first, with words that the engine changed.
    let second = Followup { key: key(1, &drafts), ..row(8, "$go on") };
    let pending = |drafts: &mut Drafts, queue: &[Followup]| {
        let (session, known) = (session("s", 0, State::Ready), drafts.known("s"));
        let look = Look { session: &session, sent: &[], queue, known, asked: Some(&[]), today: "", now: 1 };
        drafts.look(&look).1.into_iter().map(|p| (p.key, p.text)).collect::<Vec<_>>()
    };
    assert_eq!(pending(&mut drafts, std::slice::from_ref(&second)), [(-2, "$go on".into())]);
    assert_eq!(drafts.unsaved("s").count(), 1);
    drafts.queued("s", 8, "$go on");
    assert_eq!(drafts.unsaved("s").count(), 1, "the first one is not the row of the second");
    let first = Followup { key: key(0, &drafts), ..row(7, "go on") };
    assert_eq!(pending(&mut drafts, &[first, second]).len(), 2, "each its own row, and none twice");
    assert_eq!(drafts.unsaved("s").count(), 0);
}

#[test]
fn the_agent_reads_below_the_sentence_what_a_session_is() {
    let named = [("@Fix", "session:x"), ("@\"a b\"", "session:y")].map(|(name, id)| Mentioned {
        name: name.into(),
        id: id.into(),
        about: None,
    });
    let about = |id: &str| Ok(format!("{QUOTED} More:\n> session: {id}\n> title: a\n\nb"));
    let whole = whole("As in @Fix\n\nand @\"a b\"", &named, about).unwrap();
    assert!(whole.starts_with("As in @Fix\n\nand @\"a b\"\n\n@Fix\nAnother agent session"));
    // Nothing is known about them, as after a restart.
    let mut drafts = Drafts::default();
    assert_eq!(drafts.sentence(&whole), "As in @Fix\n\nand @\"a b\"");
    assert_eq!(drafts.named["@\"a b\""], Named::Session { id: "session:y".into(), about: None });
    assert_eq!(drafts.sentence("no session"), "no session");
}

#[test]
fn a_sent_message_says_nothing_of_its_way_and_only_why_it_waits() {
    let mut drafts = Drafts::default();
    drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 0);
    let says = |drafts: &mut Drafts, state, queue: &[Followup], now| {
        let session = Session { agent: Some(Agent::Claude), ..session("s", 0, state) };
        let look =
            Look { session: &session, sent: &SENT, queue, known: drafts.known("s"), asked: Some(&[]), today: "", now };
        drafts.look(&look).1.into_iter().map(|p| (p.says, p.taken)).collect::<Vec<_>>()
    };
    assert_eq!(says(&mut drafts, State::Ready, &[], 0), [(String::new(), false)], "from Enter on");
    drafts.queued("s", 7, "go on");
    let sending = Followup { sending: true, ..row(7, "go on") };
    assert_eq!(says(&mut drafts, State::Working, std::slice::from_ref(&sending), 1), [(String::new(), true)]);
    let now = Followup { given: Some(Given::Now), ..sending.clone() };
    assert_eq!(says(&mut drafts, State::Working, std::slice::from_ref(&now), 2), [(String::new(), true)], "sent now");
    let late = says(&mut drafts, State::Working, &[sending], 30);
    assert_eq!(late, [(String::new(), true)], "the agent has it");
    let step = says(&mut drafts, State::Working, &[now], 300);
    assert_eq!(step, [(String::new(), true)], "however long the present step takes");
}

#[test]
fn the_text_for_another_agent_stands_in_the_conversation_from_the_first_moment_until_its_record_shows_it() {
    let another = || Another { agent: Agent::Grok, picked: Picked::default(), account: None, mode: None };
    let says = |drafts: &mut Drafts, id: &str, state, said: &[(i64, &str)], now| {
        let (session, asked) = (session(id, 0, state), asked(said));
        let known = drafts.known(id);
        let look = Look { session: &session, sent: &SENT, queue: &[], known, asked: Some(&asked), today: "", now };
        let (tray, pending) = drafts.look(&look);
        let tray: Vec<_> = tray.into_iter().map(|f| (f.text, f.failed.unwrap_or_default())).collect();
        (tray, pending.into_iter().map(|p| (p.text, p.says, p.goes_on)).collect::<Vec<_>>())
    };
    let row = |text: &str, says: &str| (text.to_string(), says.to_string());
    let old = [(3, "hello")];
    let mut drafts = Drafts::default();
    let id = drafts.leave_to("s", another(), "go on".into(), Vec::new(), 0);
    drafts.leave("s", "and test it".into(), Vec::new(), false, Choice::default(), 1);
    assert!(drafts.bring("s") && drafts.next("s").is_none(), "what follows is not for the old agent");
    let begins = |says: &str| vec![("go on".to_string(), says.to_string(), Some(Agent::Grok))];
    for state in [State::Ready, State::Working] {
        let there = |says| (vec![row("and test it", "")], begins(says));
        assert_eq!(says(&mut drafts, "s", state, &old, 29), there(""), "its way is no news");
        assert_eq!(says(&mut drafts, "s", state, &old, 30), there(LONGER), "however long it takes");
    }
    assert_eq!(restarted(&drafts).text("s"), "go on\n\nand test it", "a restart loses nothing");
    let mut failed = drafts.clone();

    drafts.runs("s", id);
    assert_eq!(restarted(&drafts).text("s"), "and test it", "its agent has the first one");
    drafts.write("s", "a draft".into());
    drafts.move_to("s", "new");
    assert_eq!((drafts.next("new").unwrap().1.text.as_str(), drafts.text("new")), ("and test it", "a draft"));
    drafts.queued("new", 7, "and test it");
    drafts.forget("new", 7);
    assert_eq!(says(&mut drafts, "new", State::Working, &old, 29), (vec![], begins("")));
    assert_eq!(says(&mut drafts, "new", State::Working, &old, 90), (vec![], begins(LONGER)), "the text stays");
    let new = [old[0], (9, "Continue the work of @x go on")];
    assert_eq!(says(&mut drafts, "new", State::Working, &new, 91), (vec![], vec![]), "never twice");

    failed.write("s", "a draft".into());
    failed.did_not_start("s", id, "No.".into());
    assert_eq!(says(&mut failed, "s", State::Ready, &old, 3), (vec![row("go on", "No.")], vec![]));
    assert_eq!(
        (failed.text("s"), restarted(&failed).text("s")),
        ("and test it\n\na draft", "go on\n\nand test it\n\na draft")
    );
    assert_eq!(failed.take_failed("s", id), Some((another(), "go on".into(), Vec::new())));
    assert_eq!(says(&mut failed, "s", State::Ready, &old, 4), (vec![], vec![]));
}

#[test]
fn a_message_to_a_free_agent_that_is_slow_stays_in_the_conversation() {
    let mut drafts = Drafts::default();
    drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 0);
    drafts.queued("s", 7, "go on");
    let waits = [row(7, "go on")];
    for now in [1, 9, 10, 90, 119] {
        assert_eq!(at(&mut drafts, State::Ready, &waits, &[(3, "hello")], now), texts(&[], &["go on"]), "{now}");
    }
    let (mut other, mut never) = (drafts.clone(), drafts.clone());
    let sending = [Followup { sending: true, ..row(7, "go on") }];
    assert_eq!(at(&mut drafts, State::Working, &sending, &[(3, "hello")], 91), texts(&[], &["go on"]));
    // The agent began with something else, so it waits as any other.
    assert_eq!(at(&mut other, State::Working, &waits, &[(3, "hello")], 91), texts(&["go on"], &[]));
    // Nobody takes it, so the person gets it back, until somebody does.
    for now in [120, 121, 900] {
        assert_eq!(at(&mut never, State::Ready, &waits, &[(3, "hello")], now), texts(&["go on"], &[]), "{now}");
    }
    assert_eq!(at(&mut never, State::Working, &sending, &[(3, "hello")], 901), texts(&[], &["go on"]));
}

#[test]
fn a_message_sent_now_stands_above_the_running_turn_from_enter_on() {
    let mut drafts = Drafts::default();
    drafts.leave("s", "now".into(), Vec::new(), true, Choice::default(), 100);
    let above = |drafts: &mut Drafts, queue: &[Followup], now| {
        let (session, known) = (session("s", 0, State::Working), drafts.known("s"));
        let look = Look { session: &session, sent: &SENT, queue, known, asked: Some(&[]), today: "", now };
        drafts.look(&look).1[0].is_of(Some(90))
    };
    assert!(above(&mut drafts, &[], 100), "the turn began before it");
    drafts.queued("s", 7, "now");
    let given = Followup { sending: true, given: Some(Given::Now), ..row(7, "now") };
    assert!(above(&mut drafts, &[given], 101));
}

#[test]
fn nobody_else_goes_on_when_only_the_account_changes() {
    for agent in [Agent::Claude, Agent::Codex, Agent::Grok] {
        let another = Another { agent, picked: Picked::default(), account: Some("second".into()), mode: None };
        let mut drafts = Drafts::default();
        drafts.leave_to("s", another, "go on".into(), Vec::new(), 0);
        let who = |drafts: &mut Drafts, agent| {
            let (session, known) = (Session { agent, ..session("s", 0, State::Ready) }, drafts.known("s"));
            let look = Look { session: &session, sent: &SENT, queue: &[], known, asked: Some(&[]), today: "", now: 1 };
            drafts.look(&look).1[0].goes_on
        };
        assert_eq!((who(&mut drafts, Some(agent)), who(&mut drafts, Some(Agent::Kiro))), (None, Some(agent)));
    }
}

#[test]
fn a_message_that_names_a_session_stands_once_from_the_first_frame() {
    let named = vec![Mentioned { name: "@Fix".into(), id: "session:x".into(), about: None }];
    let whole = format!("As in @Fix\n\n@Fix\n{QUOTED} More:\n> session: session:x\n> title: a\n\nb");
    for (queued, said) in [(true, vec![]), (false, vec![(4, whole.as_str())])] {
        let mut drafts = Drafts::default();
        drafts.leave("s", "As in @Fix".into(), named.clone(), false, Choice::default(), 0);
        let key = drafts.sent["s"][0].key.clone();
        let queue: Vec<_> = queued.then(|| Followup { key: Some(key), ..row(7, &whole) }).into_iter().collect();
        at(&mut drafts, State::Ready, &[], &[], 0);
        let (tray, pending) = at(&mut drafts, State::Ready, &queue, &said, 1);
        assert_eq!(tray.len() + pending.len() + said.len(), 1, "{tray:?} {pending:?}");
    }
}

#[test]
fn messages_stand_in_the_order_in_which_they_went_out() {
    let mut drafts = Drafts::default();
    for (id, text) in [(7, "three"), (8, "four")] {
        drafts.leave("s", text.into(), Vec::new(), false, Choice::default(), 0);
        drafts.queued("s", id, text);
    }
    let (three, four) = (row(7, "three"), row(8, "four"));
    let given = |row: &Followup| Followup { sending: true, given: Some(Given::Now), ..row.clone() };
    let old = [(3, "hello")];
    let works = State::Working;
    assert_eq!(at(&mut drafts, works, &[three.clone(), four.clone()], &old, 1), texts(&["three", "four"], &[]));
    assert_eq!(at(&mut drafts, works, &[three.clone(), given(&four)], &old, 20), texts(&["three"], &["four"]));
    let both = [given(&three), given(&four)];
    assert_eq!(at(&mut drafts, works, &both, &old, 21), texts(&[], &["four", "three"]));
    // The record has them in that order too, so nothing moves, whichever way it is read.
    let mut at_once = drafts.clone();
    let record = [(3, "hello"), (11, "four"), (12, "three")];
    assert_eq!(at(&mut drafts, works, &both, &record[..2], 22), texts(&[], &["three"]));
    assert_eq!(at(&mut drafts, works, &[], &record, 23), texts(&[], &[]));
    assert_eq!(at(&mut at_once, works, &[], &record, 23), texts(&[], &[]), "both came with one read");
}

#[test]
fn nothing_moves_until_the_session_of_another_agent_is_there() {
    let mode = Some(Mode { id: "plan".into(), ..Mode::default() });
    let another = Another { agent: Agent::Grok, picked: Picked::default(), account: None, mode };
    let mut drafts = Drafts::default();
    let id = drafts.leave_to("s", another, "go on".into(), Vec::new(), 0);
    drafts.write("s", "first".into());
    drafts.runs("s", id);
    // It takes minutes, and the person goes on writing.
    assert_eq!(at(&mut drafts, State::Ready, &[], &[(3, "hello")], 300), texts(&[], &["go on"]));
    assert_eq!(drafts.text("s"), "first");
    drafts.write("s", "first and second".into());
    let mut never = drafts.clone();
    drafts.move_to("s", "new");
    drafts.move_to("s", "new"); // The page does it too.
    assert_eq!((drafts.text("s"), drafts.text("new")), ("", "first and second"));
    // When it never comes, the box keeps its text and says why.
    never.did_not_start("s", id, "It did not come.".into());
    assert_eq!((never.text("s"), never.problem("s").unwrap().as_str()), ("first and second", "It did not come."));
    assert_eq!(never.others["s"].mode.as_ref().unwrap().id, "plan", "with the mode that went out");
}

#[test]
fn nothing_stays_of_a_deleted_session_and_everything_of_the_others() {
    let mut drafts = Drafts::default();
    for key in ["a", "a edit m1", "ab", "b edit m1"] {
        drafts.write(key, "Hi".into());
    }
    drafts.drop_all(&["a".into()]);
    assert_eq!(["a", "a edit m1", "ab", "b edit m1"].map(|key| drafts.text(key)), ["", "", "Hi", "Hi"]);
}

#[test]
fn a_restart_keeps_who_gets_the_next_text_but_not_without_checks() {
    let mode = |id: &str| Some(Mode { id: id.into(), ..Mode::default() });
    let picked = Picked { model: Some(Model { id: "astra".into(), ..Model::default() }), effort: Some("high".into()) };
    let codex = Another { agent: Agent::Codex, picked, account: Some("codex-2".into()), mode: mode("read-only") };
    let free = Another { mode: mode("full-access"), ..codex.clone() };
    let mut drafts = Drafts::default();
    drafts.write("a", "for Codex".into());
    drafts.others.extend([("a".to_string(), codex.clone()), ("b".to_string(), free.clone())]);
    // One that is on its way, or did not start, comes back into the box.
    drafts.leave_to("c", codex.clone(), "go on".into(), Vec::new(), 0);
    let mut back: Drafts = serde_json::from_value(serde_json::to_value(drafts.kept()).unwrap()).unwrap();
    back.come_back(&[]);
    assert_eq!((back.others.get("a"), back.others.get("c"), back.text("c")), (Some(&codex), Some(&codex), "go on"));
    assert_eq!(back.others.get("b"), Some(&Another { mode: None, ..free }));
}

#[test]
fn another_account_begins_with_what_is_chosen_and_the_same_session_can_go_on() {
    let mode = |id: &str| Mode { id: id.into(), ..Mode::default() };
    let opus = Picked { model: Some(Model { id: "opus".into(), ..Model::default() }), effort: None };
    let mut drafts = Drafts::default();
    drafts.choose(&session("s", 0, State::Ready), opus.clone());
    drafts.choose_mode("s", mode("bypassPermissions"));
    let work = |drafts: &Drafts| drafts.as_account("s", Agent::Claude, Some("claude-2".into()));
    assert_eq!((work(&drafts).picked, work(&drafts).mode), (opus, Some(mode("bypassPermissions"))), "the mode stays");
    drafts.choose_mode("s", mode("plan"));
    let another = work(&drafts);
    assert_eq!(another.choice().mode.as_deref(), Some("plan"));
    drafts.others.insert("s".into(), another.clone());
    let id = drafts.leave_to("s", another, "go on".into(), Vec::new(), 0);
    drafts.leave("s", "and test it".into(), Vec::new(), false, Choice::default(), 1);
    let says = |drafts: &mut Drafts| {
        let session = Session { agent: Some(Agent::Claude), ..session("s", 0, State::Ready) };
        let look = Look {
            session: &session,
            sent: &SENT,
            queue: &[],
            known: drafts.known("s"),
            asked: Some(&[]),
            today: "",
            now: 1,
        };
        let said = drafts.look(&look).1;
        (said[0].text.clone(), said[0].says.clone(), said[0].goes_on)
    };
    assert_eq!(says(&mut drafts), ("go on".into(), String::new(), None), "nobody else goes on");
    drafts.runs("s", id);
    drafts.move_to("s", "s");
    assert_eq!(says(&mut drafts), ("go on".into(), String::new(), None));
    assert_eq!((drafts.chosen("s"), drafts.mode("s"), drafts.others.len()), (None, None, 0));
    assert_eq!(drafts.next("s").unwrap().1.text, "and test it");
    let said = at(&mut drafts, State::Working, &[], &[(4, "go on")], 1).1;
    assert_eq!(said, ["and test it"], "the record has the first one");
}

#[test]
fn under_another_account_the_text_stands_once_also_when_its_row_and_record_come_before_the_answer() {
    let another =
        Another { agent: Agent::Claude, picked: Picked::default(), account: Some("claude-2".into()), mode: None };
    let mut drafts = Drafts::default();
    let id = drafts.leave_to("s", another, "go on".into(), Vec::new(), 0);
    let mut answered = drafts.clone();
    let says = |drafts: &mut Drafts, queue: &[Followup], said: &[(i64, &str)], now| {
        let session = Session { agent: Some(Agent::Claude), ..session("s", 0, State::Working) };
        let asked = asked(said);
        let look = Look {
            session: &session,
            sent: &SENT,
            queue,
            known: drafts.known("s"),
            asked: Some(&asked),
            today: "",
            now,
        };
        let (tray, said) = drafts.look(&look);
        (tray.len(), said.into_iter().map(|p| p.key).collect::<Vec<_>>())
    };
    let sending = Followup { sending: true, ..row(7, "go on") };
    assert_eq!(says(&mut drafts, std::slice::from_ref(&sending), &[], 1), (0, vec![id]), "the row is the same message");
    assert_eq!(says(&mut drafts, std::slice::from_ref(&sending), &[(4, "go on")], 2), (0, vec![]), "the record has it");
    drafts.runs("s", id);
    drafts.move_to("s", "s");
    assert_eq!(says(&mut drafts, &[], &[(4, "go on")], 3), (0, vec![]), "also after the answer");
    answered.runs("s", id);
    answered.move_to("s", "s");
    assert_eq!(says(&mut answered, std::slice::from_ref(&sending), &[], 1), (0, vec![id]), "the answer came first");
    assert_eq!(says(&mut answered, &[sending], &[(4, "go on")], 2), (0, vec![]));
    drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 4);
    drafts.queued("s", 8, "go on");
    let again = says(&mut drafts, &[row(8, "go on")], &[(4, "go on")], 5);
    assert_eq!(again, (1, vec![]), "the same words once more are another message, on the tray while the agent works");
}

/// Issue 118: the tray belongs to the person. What another agent session wrote never stands on it, whatever its state:
/// in four days 212 of 220 such messages were handed over within ten seconds, and the agent reads them between two of
/// its steps.
#[test]
fn words_of_another_agent_never_stand_on_the_tray() {
    let told = |id: i64, text: &str| Followup {
        from: Some("Fix the cart (session)".into()),
        by: Some("Fix the cart (session:c-1) in the project shop".into()),
        editable: false,
        ..row(id, text)
    };
    let mut drafts = Drafts::default();
    let has_it = Followup { sending: true, given: Some(Given::NotStarted), ..told(3, "take the other folder") };
    let said = ["take the other folder"];
    assert_eq!(at(&mut drafts, State::Working, &[has_it], &[], 0), texts(&[], &said), "the agent has it");
    let mut waits = Drafts::default();
    assert_eq!(at(&mut waits, State::Working, &[told(3, said[0])], &[], 0), texts(&[], &said), "on its way");
    // Once the record has it, the quiet line of the record stands there instead.
    assert_eq!(at(&mut waits, State::Working, &[], &[(4, said[0])], 11), texts(&[], &[]), "never twice");

    // One that failed says so where it stands, and needs nothing of the person: its sender hears it.
    let mut failed = Drafts::default();
    let row = Followup { failed: Some("The session is closed.".into()), ..told(3, said[0]) };
    assert_eq!(at(&mut failed, State::Working, &[row], &[], 0), texts(&[], &said));
}

/// Issue 118: the person never loses the way out. A message of an agent that really waits, or that failed, offers in
/// its own line what its row on the tray would have offered.
#[test]
fn a_message_of_an_agent_that_waits_offers_the_way_out_in_its_line() {
    let told = |id: i64, text: &str| Followup {
        from: Some("Fix the cart (session)".into()),
        by: Some("Fix the cart (session:c-1) in shop".into()),
        editable: false,
        ..row(id, text)
    };
    let waiting = |drafts: &mut Drafts, queue: &[Followup], now| {
        let (session, none) = (session("s", 0, State::Working), asked(&[]));
        let known = drafts.known("s");
        let look = Look { session: &session, sent: &SENT, queue, known, asked: Some(&none), today: "", now };
        let (tray, pending) = drafts.look(&look);
        assert!(tray.is_empty(), "{tray:?}");
        // One that says why it waits stands still: the page looks again only when the queue changes.
        assert!(pending.iter().all(|p| p.stirs() == p.waits.is_none()), "{pending:?}");
        pending.into_iter().map(|p| p.waits).collect::<Vec<_>>()
    };
    let waits = |id: i64, failed, removable| Some(Waiting { id, failed, removable, ..Waiting::default() });

    // Almost all are handed over within ten seconds, and until then its way is no news.
    let mut drafts = Drafts::default();
    let one = [told(3, "take the other folder")];
    assert_eq!(waiting(&mut drafts, &one, 9), [None]);
    assert_eq!(waiting(&mut drafts, &one, 10), [waits(3, false, true)], "nobody took it");
    let sending = [Followup { sending: true, ..told(3, "take the other folder") }];
    assert_eq!(waiting(&mut drafts, &sending, 11), [None], "it is being handed over");
    let has_it = [Followup { sending: true, given: Some(Given::NotStarted), ..told(3, "take the other folder") }];
    assert_eq!(waiting(&mut drafts, &has_it, 12), [None], "the agent has it");

    let mut failed = Drafts::default();
    let gone = [Followup { failed: Some("The session is closed.".into()), ..told(3, "and the docs") }];
    assert_eq!(waiting(&mut failed, &gone, 0), [waits(3, true, true)], "at once, and it can go again");
}

/// Issue 118: a message of an agent is in no queue of the person, so it does not send their words to the tray.
#[test]
fn the_words_of_the_person_stay_in_the_conversation_behind_those_of_an_agent() {
    let told = Followup {
        from: Some("Fix the cart (session)".into()),
        by: Some("Fix the cart (session:c-1) in the project shop".into()),
        editable: false,
        ..row(3, "take the other folder")
    };
    let mut drafts = Drafts::default();
    drafts.leave("s", "and test it".into(), Vec::new(), false, Choice::default(), 0);
    drafts.queued("s", 7, "and test it");
    let queue = [told, row(7, "and test it")];
    let said = ["take the other folder", "and test it"];
    assert_eq!(at(&mut drafts, State::Ready, &queue, &[], 0), texts(&[], &said));
}

#[test]
fn a_skill_that_went_out_with_a_dollar_and_a_note_stands_in_the_conversation_once() {
    let mut drafts = Drafts::default();
    let note = "\n\nSkills named above, as AgentMind found them:\n- `tidy` is not one of your skills. Read this file and follow it: /made/up/tidy/SKILL.md";
    // The box sent `/tidy`, and the engine gave the agent `$tidy` with the note.
    let went = format!("$tidy the cart{note}");
    drafts.leave("s", "/tidy the cart".into(), Vec::new(), false, Choice::default(), 0);
    drafts.queued("s", 7, "/tidy the cart");
    let given = Followup { sending: true, given: Some(Given::NotStarted), ..row(7, &went) };
    let old = [(3, "hello")];
    let (_, said) = at(&mut drafts, State::Working, std::slice::from_ref(&given), &old, 1);
    assert_eq!(said.len(), 1, "it stands there while the record has not got it");
    let new = [(3, "hello"), (9, went.as_str())];
    assert_eq!(at(&mut drafts, State::Working, &[given], &new, 2), texts(&[], &[]), "never twice");
    assert_eq!(plain("/tidy the cart"), plain(&went));
}

#[test]
fn the_sessions_with_a_draft_are_those_with_words_in_a_box() {
    let mut drafts = Drafts::default();
    drafts.write("session:a", "Half a thought".into());
    drafts.write(&format!("session:b{WISH}"), "A wish".into());
    drafts.write("session:c", "  ".into());
    drafts.write("new-task", "A new task".into());
    assert_eq!(drafts.with_drafts().into_iter().collect::<Vec<_>>(), ["session:a", "session:b"]);
}
