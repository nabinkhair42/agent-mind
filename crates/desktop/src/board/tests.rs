use super::*;
use crate::graph::Agent;

const NOW: i64 = 100 * 24 * 60 * 60;

fn session(id: &str, project: &str, minutes_ago: i64, state: State) -> Session {
    Session {
        id: id.into(),
        title: id.into(),
        project: project.into(),
        at: NOW - minutes_ago * 60,
        agent: Some(Agent::Claude),
        state,
        ..Default::default()
    }
}

fn ids(sessions: &[Arc<Session>]) -> Vec<&str> {
    sessions.iter().map(|s| s.id.as_str()).collect()
}

#[test]
fn sessions_are_sorted_into_columns_by_state() {
    let week = 7 * 24 * 60;
    let asked = session("asked", "shop", 5, State::NeedsYou);
    let mut undelivered = session("undelivered", "blog", week * 3, State::Closed);
    undelivered.failed = Some("made up".into());
    let mut leading = session("leading", "blog", 2, State::Ready);
    leading.agents_working = 2;
    let mut silent = session("silent", "api", week * 2, State::Unknown);
    silent.was = Some(State::Working);
    let sessions = [
        asked,
        undelivered,
        leading,
        silent,
        session("unknown", "api", 70, State::Unknown),
        session("looking", "api", 80, State::Looking),
        session("busy", "shop", 1, State::Working),
        session("free", "blog", 9, State::Ready),
        session("open", "shop", 3, State::Limit),
        session("old", "shop", week, State::Closed),
        session("stopping", "shop", 3, State::Stopping),
        session("starting", "shop", 4, State::Starting),
        Session { closed: true, ..session("broke", "shop", 90, State::Failed) },
        session("done-shop", "shop", 60, State::Closed),
        session("done-blog", "blog", 50, State::Closed),
        session("done-shop-2", "shop", 40, State::Elsewhere),
    ]
    .map(Arc::new);
    let board = columns(&sessions, None, false, NOW);
    assert_eq!(ids(&board[0]), ["asked", "undelivered"]);
    assert_eq!(ids(&board[1]), ["busy", "leading", "stopping", "starting"], "its agents still work");
    assert_eq!(ids(&board[2]), ["open", "free", "silent"], "the last one was open when its agent last answered");
    assert_eq!(ids(&board[3]), ["done-shop-2", "done-blog", "done-shop", "unknown", "looking", "broke"]);
    let shop = columns(&sessions, Some("shop"), false, NOW);
    assert_eq!(ids(&shop[3]), ["done-shop-2", "done-shop", "broke", "old"], "a chosen project shows older sessions");
    assert!(ids(&columns(&sessions, None, true, NOW)[3]).contains(&"old"));
    assert_eq!(
        [older(&sessions, None, NOW), older(&sessions, Some("shop"), NOW), older(&sessions[..3], None, NOW)],
        [true, false, false]
    );
    assert_eq!(ids(&shop[0]), ["asked"]);
}

#[test]
fn a_new_card_above_the_view_does_not_move_what_is_on_screen() {
    let cards = |ids: &[&str]| ids.iter().map(|id| Arc::new(session(id, "shop", 1, State::Ready))).collect::<Vec<_>>();
    let (old, new) = (cards(&["a", "b", "c"]), cards(&["new", "a", "b", "c"]));
    assert_eq!(keep_place(&old, &new, 1), Some(2));
    assert_eq!(keep_place(&old, &cards(&["a", "c"]), 1), Some(1), "`b` is gone, so `c` takes its place");
    assert_eq!(keep_place(&old, &cards(&["a"]), 1), None);
    assert_eq!(difference(&old, &new), (0..0, 1));
    assert_eq!(difference(&new, &cards(&["new", "b", "x", "c"])), (1..3, 2));
    assert_eq!(difference(&old, &old), (3..3, 0));
    assert_eq!(difference(&old, &[]), (0..3, 0));
}
