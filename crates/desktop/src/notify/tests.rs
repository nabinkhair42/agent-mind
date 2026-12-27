use super::*;
use crate::kept::tests::session;

fn at(seconds: u64) -> Instant {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    *START + Duration::from_secs(seconds)
}

fn overview(sessions: Vec<Session>) -> Overview {
    Overview {
        sessions: sessions.into_iter().map(Arc::new).collect(),
        today: "2026-01-31".into(),
        ..Overview::default()
    }
}

fn asks(what: &str) -> Session {
    Session { needs_you: Some(what.into()), ..session("a", 1, State::NeedsYou) }
}

fn plain(state: State) -> Session {
    session("a", 1, state)
}

/// What is told when a session is in each state for so many seconds. The last one stays.
fn told(states: &[(Session, u64)]) -> Vec<String> {
    let (mut notices, mut now, mut told) = (Notices::default(), 0, Vec::new());
    let mut settle = |notices: &mut Notices, now| {
        let all = notices.settle(at(now), &Layout::default(), false, &Kept::default());
        told.extend(all.into_iter().map(|notice| notice.body));
    };
    for (session, seconds) in states {
        notices.see(&overview(vec![session.clone()]), at(now));
        now += seconds;
        settle(&mut notices, now);
    }
    settle(&mut notices, now + 60);
    told
}

#[test]
fn what_is_told_goes_by_the_change_the_setting_and_the_window() {
    use Does::*;
    let wants = |tell_finished, tell_needs| Layout { tell_finished, tell_needs, ..Layout::default() };
    let (usual, never, always) = (Layout::default(), wants(Tell::Never, false), wants(Tell::Always, true));
    // Behind another app with the usual setting, with never and with always, and then the same in front.
    for (before, now, behind, front) in [
        (Works, Finished, [true, false, true], [false, false, true]),
        (Works, Waits, [true, false, true], [false; 3]),
        (Finished, Waits, [true, false, true], [false; 3]),
        (Works, Stopped, [false; 3], [false; 3]),
        (Waits, Finished, [false; 3], [false; 3]),
        (Waits, Waits, [false; 3], [false; 3]),
        (Finished, Works, [false; 3], [false; 3]),
        (Stopped, Finished, [false; 3], [false; 3]),
    ] {
        let all = |front| [&usual, &never, &always].map(|wants| tells(before, now, wants, front));
        assert_eq!((all(false), all(true)), (behind, front), "{before:?} to {now:?}");
    }
}

#[test]
fn a_session_that_flips_tells_only_its_last_state() {
    let permission = || asks("It needs your permission to continue.");
    let (works, ready) = (|| plain(State::Working), || plain(State::Ready));
    assert_eq!(told(&[(works(), 9), (ready(), 9), (ready(), 9)]), ["Finished · shop"]);
    assert_eq!(told(&[(works(), 9), (ready(), 1), (works(), 9), (ready(), 9)]), ["Finished · shop"]);
    assert_eq!(told(&[(works(), 9), (permission(), 1), (works(), 1), (ready(), 9)]), ["Finished · shop"]);
    assert_eq!(told(&[(works(), 9), (permission(), 1), (works(), 9)]), Vec::<String>::new(), "it was given at once");
    assert_eq!(
        told(&[(ready(), 9), (works(), 1), (permission(), 9), (works(), 1), (permission(), 9)]),
        ["Needs your permission · shop"; 2],
        "a second question is news"
    );
}

#[test]
fn what_nobody_saw_happen_is_not_told() {
    let nothing = Vec::<String>::new();
    for first in [plain(State::Ready), plain(State::Closed), asks("It asked you a question.")] {
        assert_eq!(told(&[(first.clone(), 9)]), nothing, "it was so when it was first read");
        assert_eq!(told(&[(plain(State::Looking), 9), (first, 9)]), nothing, "AgentMind just started");
    }
    assert_eq!(told(&[(plain(State::Working), 9), (plain(State::Unknown), 9), (plain(State::Working), 9)]), nothing);
    assert_eq!(
        told(&[(plain(State::Working), 9), (plain(State::Elsewhere), 9), (plain(State::Closed), 9)]),
        ["Finished · shop"],
        "its computer is back"
    );
    let leads = Session { agents_working: 1, ..plain(State::Ready) };
    assert_eq!(told(&[(plain(State::Working), 9), (leads, 9)]), nothing, "its agents go on");
    let stopped = Session { paused: Some(Paused::Stopped), ..plain(State::Ready) };
    assert_eq!(told(&[(plain(State::Working), 9), (stopped, 9)]), nothing);
}

#[test]
fn only_sessions_of_this_person_are_told_and_each_once() {
    let all = |state| {
        let there = ["session:@1/a", "session:@2/a"]
            .map(|id| Session { computer: Some("There".into()), ..session(id, 1, state) });
        let twice = Session { project: "blog".into(), ..session("session:a", 1, state) };
        Overview { own: vec![2], ..overview([[session("session:a", 1, state), twice], there].concat()) }
    };
    let mut notices = Notices::default();
    assert!(!notices.see(&all(State::Working), at(0)));
    assert!(notices.see(&all(State::Ready), at(1)) && !notices.see(&all(State::Ready), at(2)));
    let mut settle = |now| {
        let mut all = notices.settle(at(now), &Layout::default(), false, &Kept::default());
        all.sort_by(|a, b| a.session.cmp(&b.session));
        all.into_iter().map(|notice| notice.session).collect::<Vec<_>>()
    };
    assert!(settle(2).is_empty(), "not yet still");
    assert_eq!(settle(3), ["session:@2/a", "session:a"]);
    assert!(settle(9).is_empty());
}

#[test]
fn a_locked_screen_shows_the_name_and_plain_words_only() {
    let body = |session: Session| notice(&session, "2026-01-31").body;
    let paused = |paused| Session {
        state: if paused == Paused::Error { State::Failed } else { State::Limit },
        paused: Some(paused),
        ..plain(State::Ready)
    };
    let credit = |until: Option<&str>| paused(Paused::Credit { until: until.map(String::from) });
    assert_eq!(
        [paused(Paused::Error), credit(Some("2026-01-31 14:05")), credit(None)].map(body),
        ["Stopped with an error · shop", "Out of credit until 14:05 · shop", "Out of credit · shop"]
    );
    assert_eq!(
        [
            "Wants to run rm -r made-up",
            "It needs your permission to leave the sandbox.",
            "It asked you a question.",
            "It is waiting for you: made up.",
        ]
        .map(|what| body(asks(what))),
        [
            "Needs your permission · shop",
            "Needs your permission · shop",
            "Asks a question · shop",
            "Waits for you · shop"
        ]
    );
    let mut kept = Kept::default();
    kept.names.insert("a".into(), "Own name password=zebrafish1".into());
    let mut notices = Notices::default();
    notices.see(&overview(vec![plain(State::Working)]), at(0));
    notices.see(&overview(vec![plain(State::Ready)]), at(1));
    let told = notices.settle(at(9), &Layout::default(), false, &kept);
    assert_eq!(told[0].title, "Own name password=[secret removed: password]");
}
