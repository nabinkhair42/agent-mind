use super::*;
// The kit has a `test` of its own.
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
    assert!(matches!(live.seconds(), Some(60..90)) && live.second());
    live.show(Picture::of(Live { doing: Some(Doing::Asks), ..works.clone() }));
    assert!(live.seconds().is_none() && !live.second(), "the person's time does not count");
    live.show(Picture::of(works.clone()));
    assert!(!live.ended);
    live.show(Picture::of(Live { words: vec!["Done.".into()], ..Live::default() }));
    assert!(live.ended);
    assert!(live.there(&["Done."]) && !live.second());
    live.arrived();
    assert!(!live.there(&["Done."]) && live.there(&[]));
    live.show(Picture::default());
    assert!(!live.there(&[]) && live.ended);
    live.show(Picture::of(works));
    assert!(!live.ended, "the next turn runs");

    // Here the message comes first, and then the end of the turn.
    let mut live = Following::fixed(Live { doing: Some(Doing::Works), ..Live::default() });
    live.arrived();
    assert!(live.there(&[]));
    live.show(Picture::default());
    assert!(!live.there(&[]));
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

    // A thought opens to its words, and keeps its number when it is over.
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
    assert!(!gone.second());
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
