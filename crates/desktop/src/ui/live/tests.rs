use super::*;
use core::prelude::v1::test;

#[test]
fn words_go_when_the_conversation_has_them() {
    let live = Following::fixed(Live { words: vec!["I look at the cart and the coupon.".into()], ..Live::default() });
    let new = |said: &[&str]| live.new_words(said).count();
    assert_eq!(new(&[]), 1);
    assert_eq!(new(&["I look at the shop."]), 1);
    assert_eq!(new(&["First.\n\nI look at the cart and the coupon."]), 0);
    assert_eq!(new(&["First.\n\nI look at the cart and"]), 0, "it is written bit by bit");
    assert!(live.there(&[]) && !live.there(&["I look at the cart and the coupon."]));
}

#[test]
fn the_line_waits_for_the_message_and_its_time_stands_still() {
    let works = Live { doing: Some(Doing::Works), since: Some(now() - 100), waited: 40, ..Live::default() };
    let mut live = Following::fixed(works.clone());
    // The clock goes on meanwhile, for seconds on a busy computer.
    assert!(matches!(live.seconds(), Some(60..90)) && live.second(&[]));
    live.show(Picture::of(Live { doing: Some(Doing::Asks), ..works.clone() }));
    assert!(live.seconds().is_none() && !live.second(&[]), "the person's time does not count");
    live.show(Picture::of(works.clone()));
    assert!(!live.ended);
    live.show(Picture::of(Live { words: vec!["Done.".into()], ..Live::default() }));
    assert!(live.ended);
    assert!(live.there(&["Done."]) && !live.second(&[]));
    live.arrived();
    assert!(!live.there(&["Done."]) && live.there(&[]));
    live.show(Picture::default());
    assert!(!live.there(&[]) && live.ended);
    live.show(Picture::of(works));
    assert!(!live.ended, "the next turn runs");

    let mut live = Following::fixed(Live { doing: Some(Doing::Works), ..Live::default() });
    live.arrived();
    assert!(live.there(&[]));
    live.show(Picture::default());
    assert!(!live.there(&[]));
}

#[test]
fn the_steps_of_a_turn_stay_until_the_record_has_them() {
    let ran = Now { step: Step::new(Kind::Ran, "make 1"), runs: false };
    let works = Live { doing: Some(Doing::Works), steps: vec![ran], words: vec!["I look.".into()], ..Live::default() };
    let ended = |words: &str, ago: Duration| {
        let mut live = Following::fixed(works.clone());
        live.show(Picture::of(Live { words: vec![words.into()], ..Live::default() }));
        live.over = live.over.map(|(_, at)| (Instant::now() - ago, at));
        live
    };
    let mut live = ended("It works.", STAY);
    assert!(!live.second(&["I look."]) && live.steps(&["I look."]).len() == 1, "it is written down late");
    live.arrived();
    assert!(live.steps(&["I look."]).is_empty());
    let (mut never, mut there) = (ended("It works.", LATE), ended("It works.", STAY));
    assert!(never.second(&["I look."]) && never.steps(&["I look."]).is_empty());
    assert!(there.second(&["It works."]) && !there.there(&["It works."]), "nothing is awaited");
}

#[test]
fn the_last_steps_stand_there_until_the_conversation_has_them() {
    let ran = |n: usize| Now { step: Step::new(Kind::Ran, &format!("make {n}")), runs: n == 19 };
    let works = Live { doing: Some(Doing::Works), steps: (0..20).map(ran).collect(), ..Live::default() };
    let mut live = Following::fixed(works.clone());
    assert_eq!(live.steps(&[]).len(), MOST + 1);
    live.unfold_step(EARLIER);
    assert_eq!(live.steps(&[]).len(), 21);
    live.fold();
    assert!(live.steps(&[]).is_empty());
    live.fold();
    live.show(Picture::of(Live { told: true, words: vec!["It builds.".into()], ..works }));
    assert_eq!((live.steps(&["I look."]).len(), live.steps(&["It builds."]).len()), (21, 0));
    // The turn ends with other words, and the steps wait with the line for the message.
    live.show(Picture::of(Live { words: vec!["It works.".into()], ..Live::default() }));
    assert_eq!((live.steps(&["It builds."]).len(), live.steps(&["It works."]).len()), (21, 0));

    let thought = |runs| {
        let step = Step { more: "In cents.".into(), ..Step::new(Kind::Thought, "Counting") };
        Live { doing: Some(Doing::Works), steps: vec![ran(1), Now { step, runs }], ..Live::default() }
    };
    let mut live = Following::fixed(Live { thought: "In cents.".into(), steps: vec![ran(1)], ..thought(true) });
    live.unfold_step(live.steps(&[])[1].done.as_ref().unwrap().n);
    assert_eq!(live.steps(&[]).len(), 3);
    live.show(Picture::of(thought(false)));
    assert_eq!(live.steps(&[])[2].body, "In cents.");
}

#[test]
fn the_word_is_the_agents_own_or_a_plain_one() {
    let word = |word: &str| Picture::of(Live { doing: Some(Doing::Works), word: word.into(), ..Live::default() }).word;
    assert_eq!([word("Calculating…"), word("")], ["Calculating…", "Working"]);
}

#[test]
fn a_reason_stands_where_the_steps_would() {
    let note = "ben is offline.".to_string();
    let works = Following::fixed(Live { doing: Some(Doing::Works), note: note.clone(), ..Live::default() });
    assert!(matches!(&works.steps(&[])[0].done.as_ref().unwrap().what, What::Note(shown) if *shown == note));
    // It worked when it was last heard of. Nothing moves, because nobody knows what it does now.
    let mut gone = Following::fixed(Live { note: note.clone(), ..Live::default() });
    assert!(gone.there(&[]) && gone.steps(&[]).is_empty() && gone.picture.line.as_deref() == Some(&note));
    assert!(!gone.second(&[]));
}

#[test]
fn words_keep_their_key_while_they_grow_and_others_go() {
    let live = |words: &[&str]| {
        Picture::of(Live { words: words.iter().map(|text| text.to_string()).collect(), ..Live::default() })
    };
    let mut following = Following::fixed(Live { words: vec!["One.".into(), "Two".into()], ..Live::default() });
    let key = |n: i64| i64::MIN + n;
    assert_eq!(following.keys, [key(1), key(2)]);
    following.show(live(&["Two and more"]));
    assert_eq!(following.keys, [key(2)]);
    following.show(live(&["Two and more", "Three"]));
    assert_eq!(following.keys, [key(2), key(3)]);
    following.show(live(&[]));
    following.show(live(&["Two", "Two"]));
    assert_eq!(following.keys, [key(4), key(5)], "a message may still have the ones before");
}

#[test]
fn what_is_open_does_not_go_over_to_the_next_steps() {
    let ran = |id: &str| Now { step: Step { id: id.into(), ..Step::new(Kind::Ran, "make") }, runs: false };
    let works = |ids: &[&str]| {
        Picture::of(Live {
            doing: Some(Doing::Works),
            steps: ids.iter().map(|id| ran(id)).collect(),
            ..Live::default()
        })
    };
    let result = || vec![transcript::row(NOW, 3, 2, What::Note("ok".into()), Vec::new())];
    let opened = || {
        let mut live = Following::fixed(Live::default());
        live.show(works(&["a"]));
        assert!(live.unfold_step(2).is_some());
        live.printed(2, result());
        assert_eq!(live.steps(&[]).len(), 2);
        live
    };
    let mut live = opened();
    live.show(works(&["a", "b"]));
    assert_eq!(live.steps(&[]).len(), 3, "one more step closes nothing");
    // The agent said something in between, so its next step has the number of the first one.
    let mut live = opened();
    live.show(works(&["b"]));
    assert_eq!(live.steps(&[]).len(), 1);
    // The same in the next turn.
    let mut live = opened();
    live.show(Picture::default());
    live.arrived();
    live.show(works(&["b"]));
    assert_eq!(live.steps(&[]).len(), 1);
}
