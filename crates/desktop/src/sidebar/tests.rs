use super::*;
use crate::graph::Latest;

fn session(id: &str, project: &str, at: i64, state: State) -> Arc<Session> {
    Arc::new(Session {
        id: id.into(),
        title: id.into(),
        project: project.into(),
        at: at * 60,
        agent: None,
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
    })
}

#[test]
fn rows_are_held_unless_the_first_open_session_is_missing() {
    let before = [session("a", "shop", 9, State::Working), session("b", "shop", 1, State::Working)];
    let after = [session("a", "shop", 1, State::Working), session("b", "shop", 9, State::Finished)];
    assert!(!hold(&mut [], &before, &after));
    // At launch, also with a pin or a follow-up that failed.
    let unknown = [session("a", "shop", 9, State::Finished)];
    assert!(!hold(&mut lines(&unknown, &[], None, None, &Unfolded::default()), &unknown, &after));
    assert!(!hold(&mut lines(&unknown, &["a".into()], None, None, &Unfolded::default()), &unknown, &after));
    let looking = [session("a", "shop", 9, State::Looking)];
    assert!(!hold(&mut lines(&looking, &[], None, None, &Unfolded::default()), &looking, &after));
    assert!(hold(&mut lines(&looking, &[], None, None, &Unfolded::default()), &looking, &unknown));
    let failed = [Arc::new(Session { failed: Some("no".into()), ..(*unknown[0]).clone() })];
    assert!(!hold(&mut lines(&failed, &[], None, None, &Unfolded::default()), &failed, &after));
    assert!(hold(&mut lines(&unknown, &[], None, None, &Unfolded::default()), &unknown, &unknown));
    let mut held = lines(&before, &[], None, None, &Unfolded::default());
    assert!(hold(&mut held, &before, &after));
    assert_eq!(held[1..], [Line::Session(after[0].clone()), Line::Session(after[1].clone())]);
}

fn read(lines: Vec<Line>) -> String {
    let name = |line| match line {
        Line::Pinned => "Pinned".into(),
        Line::Project { name, open } => format!("{name}:{open}"),
        Line::Session(s) => s.id.clone(),
        Line::Rest { open, .. } => format!("rest:{open}"),
        Line::More { count, open } => format!("more:{count}:{open}"),
    };
    lines.into_iter().map(name).collect::<Vec<_>>().join(" ")
}

#[test]
fn projects_follow_the_board_and_pinned_sessions_stand_once() {
    let sessions = [
        session("old", "shop", 1, State::Finished),
        session("done", "blog", 9, State::Finished),
        session("ready", "api", 8, State::Ready),
        session("busy", "shop", 2, State::Working),
    ];
    let names = |pinned: &[&str], current| {
        let pinned: Vec<_> = pinned.iter().map(|id| id.to_string()).collect();
        read(lines(&sessions, &pinned, current, None, &Unfolded::default()))
    };
    assert_eq!(names(&[], None), "shop:1 busy old api:1 ready blog:0 done");
    assert_eq!(names(&["ready", "old", "gone"], Some("old")), "Pinned ready old shop:1 busy api:1 blog:0 done");
}

#[test]
fn a_project_shows_its_open_and_latest_sessions_until_all_are_asked_for() {
    let mut sessions: Vec<_> = (1..=7).map(|at| session(&format!("f{at}"), "shop", at, State::Finished)).collect();
    let mut unfolded = Unfolded::default();
    assert_eq!(read(lines(&sessions, &[], None, None, &unfolded)), "shop:0 f7 f6 f5 f4 f3 rest:false");
    // The one on screen always has a row, and a single one needs no other row to stand behind.
    assert_eq!(read(lines(&sessions, &[], Some("f1"), None, &unfolded)), "shop:0 f7 f6 f5 f4 f1 rest:false");
    assert_eq!(read(lines(&sessions[1..], &[], None, None, &unfolded)), "shop:0 f7 f6 f5 f4 f3 f2");
    sessions.extend((1..=6).map(|at| session(&format!("w{at}"), "shop", at, State::Working)));
    assert_eq!(read(lines(&sessions, &[], None, None, &unfolded)), "shop:6 w6 w5 w4 w3 w2 w1 rest:false");
    unfolded.sessions.insert("shop".into());
    assert_eq!(
        read(lines(&sessions, &[], None, None, &unfolded)),
        "shop:6 w6 w5 w4 w3 w2 w1 f7 f6 f5 f4 f3 f2 f1 rest:true"
    );
}

#[test]
fn a_folded_project_lists_only_the_session_on_screen() {
    let mut sessions: Vec<_> = (1..=7).map(|at| session(&format!("f{at}"), "shop", at, State::Finished)).collect();
    sessions.push(session("ready", "api", 8, State::Ready));
    let rows = |pinned: &[String], current| {
        let mut lines = lines(&sessions, pinned, current, None, &Unfolded::default());
        fold(&mut lines, &["shop".into()].into(), current);
        read(lines)
    };
    assert_eq!(rows(&[], None), "api:1 ready shop:0");
    assert_eq!(rows(&["f2".into()], Some("f1")), "Pinned f2 api:1 ready shop:0 f1");
}

#[test]
fn many_projects_stand_behind_the_last_row() {
    let mut sessions = vec![session("busy", "shop", 1, State::Working)];
    sessions.extend(
        "abcdefgh"
            .chars()
            .enumerate()
            .map(|(ix, id)| session(&id.to_string(), &id.to_uppercase().to_string(), 20 - ix as i64, State::Finished)),
    );
    let rows = |pinned: &[String], current, project, projects| {
        let rows = lines(&sessions, pinned, current, project, &Unfolded { projects, ..Unfolded::default() });
        read(rows.into_iter().filter(|line| !matches!(line, Line::Session(_))).collect())
    };
    assert_eq!(rows(&[], None, None, false), "shop:1 A:0 B:0 C:0 D:0 more:4:false");
    // The row goes to the end, and a click on a project moves nothing.
    assert_eq!(rows(&[], None, None, true), "shop:1 A:0 B:0 C:0 D:0 E:0 F:0 G:0 H:0 more:4:true");
    assert_eq!(rows(&[], None, Some("G"), true), rows(&[], None, None, true));
    // A pin and the page on screen are always listed.
    assert_eq!(rows(&["h".into()], None, Some("G"), false), "Pinned shop:1 G:0 H:0 A:0 B:0 more:4:false");
    assert_eq!(rows(&[], Some("f"), None, false), "shop:1 F:0 A:0 B:0 C:0 more:4:false");
    // Pinned projects come first in the order of their pins, and one that is gone changes nothing.
    let pins = ["H", "gone", "B"].map(project_pin);
    assert_eq!(rows(&pins, None, None, false), "H:0 B:0 shop:1 A:0 C:0 more:4:false");
    // For two it is not worth it.
    assert_eq!(
        read(lines(&sessions[..7], &[], None, None, &Unfolded::default())),
        "shop:1 busy A:0 a B:0 b C:0 c D:0 d E:0 e F:0 f"
    );
}
