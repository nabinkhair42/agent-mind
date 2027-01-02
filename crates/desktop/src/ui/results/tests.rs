use super::*;
use agentmind_desktop::graph::State;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;

pub fn session(id: &str, title: &str) -> Arc<Session> {
    Arc::new(Session {
        id: id.into(),
        title: title.into(),
        project: String::new(),
        at: 0,
        state: State::Closed,
        ..Default::default()
    })
}

fn name(row: &Row) -> String {
    match row {
        Row::Heading(name) => format!("# {name}"),
        Row::Session(s) => s.title.clone(),
        Row::Hit(hit, s) => format!("- {} in {}", hit.text, s.id),
        Row::More(count, s) => format!("+ {count:?} in {}", s.id),
        Row::Command(command) => command.name.into(),
        Row::File(_) => unreachable!("files are searched on their own"),
        Row::Failed(why) => why.clone(),
    }
}

fn found(id: &str, more: Option<usize>) -> Found {
    let hit = Hit { kind: "user".into(), at: 0, message: Some(1), text: id.into() };
    Found { session: id.into(), hits: vec![hit], more }
}

#[test]
fn a_session_stands_once_with_what_was_found_below_it() {
    let sessions = [session("a", "Dark cart"), session("b", "Cart"), session("c", "Other")];
    let shown = |query: &str, titled: &[Arc<Session>], found| -> Vec<String> {
        arranged(query, titled, &sessions, found).iter().map(name).collect()
    };
    let all = vec![found("c", None), found("gone", None), found("a", Some(12))];
    assert_eq!(
        shown("dark", &sessions[..1], all),
        [
            "# Commands",
            "Dark look",
            "Settings: Appearance",
            "# Sessions",
            "Dark cart",
            "- a in a",
            "+ Some(12) in a",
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
fn a_command_whose_word_was_typed_stands_above_the_sessions() {
    let sessions = [session("a", "Usage chart"), session("b", "Fix cart rounding")];
    let shown = |query: &str, titled: &[Arc<Session>]| -> Vec<String> {
        arranged(query, titled, &sessions, vec![found("b", Some(0))]).iter().map(name).collect()
    };
    assert_eq!(
        shown("usage", &sessions[..1]),
        ["# Commands", "Settings: Usage", "# Sessions", "Usage chart", "Fix cart rounding", "- b in b"]
    );
    assert_eq!(shown("cart", &sessions[1..]), ["# Sessions", "Fix cart rounding", "- b in b"]);
    let settings = shown("settings", &[]);
    assert_eq!(settings.iter().take_while(|row| *row != "# More commands").count(), 1 + ON_TOP);
}

#[gpui_kit::test]
fn the_chosen_row_stays_when_what_was_found_comes(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-results-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    let sessions = [session("a", "Usage chart"), session("b", "Other")];
    let results = cx.new(|_| Results::new(shared));
    results.update(cx, |results, cx| {
        results.search("usage".into(), &sessions, cx);
        assert_eq!(name(&results.rows[results.selected]), "Settings: Usage");
        results.move_by(2, cx);
        assert_eq!(name(&results.rows[results.selected]), "Usage chart");
        results.place(vec![found("b", None), found("a", None)]);
        assert_eq!(name(&results.rows[results.selected]), "Usage chart");
    });
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn commands_appear_when_their_words_are_typed() {
    let named = |query: &str| commands(query).map(|c| c.name).collect::<Vec<_>>();
    assert_eq!(named("New ta"), ["New task"]);
    assert_eq!(named("look"), ["Light look", "Dark look", "System look", "Settings: Devices"]);
    assert_eq!(named("usage"), ["Settings: Usage"]);
    assert_eq!(named("dev"), ["Settings: Devices"]);
    let first = |query: &str| named(query).first().copied();
    for (query, page) in [
        ("limits", "Settings: Usage"),
        ("tokens", "Settings: Usage"),
        ("accounts", "Settings: Providers"),
        ("computers", "Settings: Devices"),
        ("keys", "Settings: Keyboard shortcuts"),
        ("theme", "Settings: Appearance"),
        ("appearance", "Settings: Appearance"),
        ("accent", "Settings: Appearance"),
        ("color", "Settings: Appearance"),
        ("status bar", "Settings: Appearance"),
        ("board", "Board"),
        ("needs", "Needs you"),
    ] {
        assert_eq!(first(query), Some(page), "{query}");
    }
    // "Dark look" and "Light look" answer their own words first, and the page stands right behind.
    for word in ["dark", "light", "look"] {
        assert!(named(word).contains(&"Settings: Appearance") || word == "look", "{word}");
    }
    assert_eq!(named("dark")[..2], ["Dark look", "Settings: Appearance"]);
    assert!(!named("theme").contains(&"Settings: General"));
    for page in Page::ALL {
        assert!(named(page.name()).contains(&format!("Settings: {}", page.name()).as_str()), "{}", page.name());
    }
    assert_eq!(named("theme d"), ["Dark look", "Settings: Appearance"]);
    assert_eq!(named("settings").len(), Page::ALL.len());
    assert_eq!(named("archived"), ["Settings: Archived sessions"]);
    for nothing in ["", "s", "ook", "new cart"] {
        assert!(named(nothing).is_empty(), "{nothing}");
    }
}
