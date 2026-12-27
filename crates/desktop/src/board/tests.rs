use super::*;
use crate::graph::{Agent, Latest};

const NOW: i64 = 100 * 24 * 60 * 60;

fn session(id: &str, project: &str, minutes_ago: i64, state: State) -> Session {
    Session {
        id: id.into(),
        title: id.into(),
        project: project.into(),
        at: NOW - minutes_ago * 60,
        agent: Some(Agent::Claude),
        computer: None,
        state,
        needs_you: None,
        blocked: None,
        folder: None,
        worktree: None,
        removed: None,
        resumes: false,
        latest: Latest::default(),
        agents_working: 0,
        queued: 0,
        failed: None,
        followup: None,
        model: None,
        effort: None,
        was_open: false,
        goes_on: false,
        needs_app: false,
        copies: false,
        others: Vec::new(),
        joinable: false,
        attach: None,
        paused: None,
        rights: None,
        earlier: Vec::new(),
        account: None,
        speaks: None,
    }
}

fn ids(sessions: &[Arc<Session>]) -> Vec<&str> {
    sessions.iter().map(|s| s.id.as_str()).collect()
}

#[test]
fn sessions_are_sorted_into_columns_by_state() {
    let week = 7 * 24 * 60;
    let mut asked = session("asked", "shop", 5, State::Working);
    asked.needs_you = Some("permission".into());
    let mut undelivered = session("undelivered", "blog", week * 3, State::Finished);
    undelivered.failed = Some("made up".into());
    let mut leading = session("leading", "blog", 2, State::Ready);
    leading.agents_working = 2;
    let mut silent = session("silent", "api", week * 2, State::Unknown);
    silent.was_open = true;
    let sessions = [
        asked,
        undelivered,
        leading,
        silent,
        session("unknown", "api", 70, State::Unknown),
        session("looking", "api", 80, State::Looking),
        session("busy", "shop", 1, State::Working),
        session("free", "blog", 9, State::Ready),
        session("open", "shop", 3, State::Open),
        session("old", "shop", week, State::Finished),
        session("done-shop", "shop", 60, State::Finished),
        session("done-blog", "blog", 50, State::Finished),
        session("done-shop-2", "shop", 40, State::Elsewhere),
    ]
    .map(Arc::new);
    let board = columns(&sessions, None, false, NOW);
    assert_eq!(ids(&board[0]), ["asked", "undelivered"]);
    assert_eq!(ids(&board[1]), ["busy", "leading"], "its agents still work");
    assert_eq!(ids(&board[2]), ["open", "free", "silent"], "the last one was open when its agent last answered");
    assert_eq!(ids(&board[3]), ["done-shop-2", "done-blog", "done-shop", "unknown", "looking"]);
    let shop = columns(&sessions, Some("shop"), false, NOW);
    assert_eq!(ids(&shop[3]), ["done-shop-2", "done-shop", "old"], "a chosen project shows older sessions");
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
