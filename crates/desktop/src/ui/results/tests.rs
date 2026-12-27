use super::*;
use agentmind_desktop::graph::State;
// The kit has a `test` of its own.
use core::prelude::v1::test;

pub fn session(id: &str, title: &str) -> Arc<Session> {
    Arc::new(Session {
        id: id.into(),
        title: title.into(),
        project: String::new(),
        at: 0,
        agent: None,
        computer: None,
        state: State::Finished,
        needs_you: None,
        blocked: None,
        folder: None,
        worktree: None,
        removed: None,
        resumes: false,
        latest: Default::default(),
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
fn a_session_stands_once_with_what_was_found_below_it() {
    let sessions = [session("a", "Dark cart"), session("b", "Cart"), session("c", "Other")];
    let hit = |text: &str| Hit { kind: "user".into(), at: 0, message: Some(1), text: text.into() };
    let found = |id: &str, more| Found { session: id.into(), hits: vec![hit(id)], more };
    let shown = |query: &str, titled: &[Arc<Session>], found| -> Vec<String> {
        let name = |row: Row| match row {
            Row::Heading(name) => format!("# {name}"),
            Row::Session(s) => s.title.clone(),
            Row::Hit(hit, s) => format!("- {} in {}", hit.text, s.id),
            Row::More(count, s) => format!("+ {count:?} in {}", s.id),
            Row::Command(command) => command.name.into(),
            Row::Failed(why) => why,
        };
        arranged(query, titled, &sessions, found).into_iter().map(name).collect()
    };
    // One of a session that the window does not know is left out.
    let all = vec![found("c", None), found("gone", None), found("a", Some(12))];
    assert_eq!(
        shown("dark", &sessions[..1], all),
        [
            "# Sessions",
            "Dark cart",
            "- a in a",
            "+ Some(12) in a",
            "# Commands",
            "Dark look",
            "# More sessions",
            "Other",
            "- c in c",
            "+ None in c"
        ]
    );
    assert_eq!(
        shown("cart", &sessions[..2], vec![found("c", Some(0))]),
        ["# Sessions", "Dark cart", "Cart", "Other", "- c in c"]
    );
    assert_eq!(shown("zebra", &[], vec![found("c", Some(0))]), ["# Sessions", "Other", "- c in c"]);
    assert_eq!(shown("", &sessions[2..], vec![]), ["# Latest sessions", "Other"]);
}

#[test]
fn commands_appear_when_their_words_are_typed() {
    let named = |query: &str| commands(query).map(|c| c.name).collect::<Vec<_>>();
    assert_eq!(named("New ta"), ["New task"]);
    assert_eq!(named("look"), ["Settings: Devices", "Light look", "Dark look", "System look"]);
    assert_eq!(named("theme d"), ["Dark look"]);
    assert_eq!(named("settings").len(), Page::ALL.len());
    assert_eq!(named("archived"), ["Settings: Archived sessions"]);
    for nothing in ["", "s", "ook", "new cart"] {
        assert!(named(nothing).is_empty(), "{nothing}");
    }
}
