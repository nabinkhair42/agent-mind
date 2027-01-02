use super::*;
use crate::board::COLUMNS;
use crate::graph::State;

const NOW: i64 = 100 * 24 * 60 * 60;

fn session(id: &str, project: &str, minutes_ago: i64, state: State) -> Arc<Session> {
    let at = NOW - minutes_ago * 60;
    Arc::new(Session { id: id.into(), title: id.into(), project: project.into(), at, state, ..Default::default() })
}

fn ids(all: &[&str]) -> Vec<String> {
    all.iter().map(|id| id.to_string()).collect()
}

#[test]
fn the_page_has_the_sessions_of_the_boards_column_of_all_projects() {
    let mut failed = Session::clone(&session("failed", "blog", 60 * 24 * 30, State::Closed));
    failed.failed = Some("made up".into());
    let mut there = Session::clone(&session("there", "api", 3, State::NeedsYou));
    there.computer = Some("Made-up PC".into());
    let all = [
        session("older", "shop", 20, State::NeedsYou),
        session("works", "shop", 1, State::Working),
        Arc::new(failed),
        Arc::new(there),
        session("newest", "blog", 1, State::NeedsYou),
        session("ready", "blog", 2, State::Ready),
    ];
    let page: Vec<_> = asking(&all, NOW).iter().map(|s| s.id.clone()).collect();
    let board = columns(&all, None, false, NOW);
    let column = COLUMNS.iter().position(|c| *c == Column::NeedsYou).unwrap();
    assert_eq!(page, board[column].iter().map(|s| s.id.clone()).collect::<Vec<_>>());
    assert_eq!(page, ids(&["newest", "there", "older", "failed"]), "the newest first, a failed turn too");
    assert_eq!(count(&all), page.len());
}

#[test]
fn a_card_that_comes_never_takes_the_keyboard_and_the_next_one_waits_to_be_seen() {
    let now = Instant::now();
    let mut chosen = Chosen::default();
    chosen.choose(Some("b".into()), Some("q1".into()), None);
    assert!(chosen.takes_keys(now));

    // New ones above and below: the same card stays chosen, and may take a key at once.
    chosen.follow(&ids(&["a", "b"]), &ids(&["new", "a", "b", "other"]), now);
    assert_eq!(chosen.id.as_deref(), Some("b"));
    assert!(chosen.takes_keys(now));

    // It was answered and went: the one after it, which was there before, is chosen and waits.
    chosen.follow(&ids(&["new", "a", "b", "other"]), &ids(&["late", "new", "a", "other"]), now);
    assert_eq!(chosen.id.as_deref(), Some("other"));
    assert!(!chosen.takes_keys(now) && !chosen.takes_keys(now + SEE / 2));
    assert!(chosen.takes_keys(now + SEE));

    // The last one went: the one before it.
    chosen.follow(&ids(&["late", "new", "a", "other"]), &ids(&["late", "new", "a"]), now);
    assert_eq!(chosen.id.as_deref(), Some("a"), "and never one that came after the chosen one went");

    // Nothing was there before it but newcomers: nothing is chosen.
    chosen.choose(Some("x".into()), None, None);
    chosen.follow(&ids(&["x"]), &ids(&["came"]), now);
    assert_eq!(chosen.id, None);
    assert!(!chosen.takes_keys(now));
}

#[test]
fn what_the_chosen_card_asks_anew_waits_to_be_seen() {
    let now = Instant::now();
    let mut chosen = Chosen::default();
    chosen.choose(Some("a".into()), Some("q1".into()), None);
    chosen.asks(Some("q1"), now);
    assert!(chosen.takes_keys(now), "the same question");
    chosen.asks(Some("q2"), now);
    assert!(!chosen.takes_keys(now + SEE / 2), "another command in the same session");
    assert!(chosen.takes_keys(now + SEE));
    chosen.asks(None, now + SEE);
    chosen.asks(Some("q3"), now + SEE);
    assert!(!chosen.takes_keys(now + SEE));

    // Coming to the page is no choice of a card.
    chosen.choose(Some("a".into()), Some("q3".into()), Some(now));
    assert!(!chosen.takes_keys(now) && chosen.takes_keys(now + SEE));
}
