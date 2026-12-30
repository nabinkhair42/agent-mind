use super::*;
use crate::board::columns;
use crate::graph::State;
use crate::sidebar::{Line, lines};

pub fn session(id: &str, at: i64, state: State) -> Session {
    Session { id: id.into(), title: id.into(), project: "shop".into(), at, state, ..Default::default() }
}

#[test]
fn an_archived_session_is_out_of_the_lists_until_something_happens() {
    let mut kept = Kept::default();
    let (open, other) = (session("open", 100, State::Ready), session("other", 90, State::Ready));
    kept.pin("open");
    kept.archive(&open, 200);
    assert!(kept.pinned.is_empty(), "the archive takes the pin away");

    let all = [open.clone(), other].map(Arc::new);
    assert!(!kept.wake(&all));
    let listed = kept.listed(&all);
    assert!(
        !lines(&listed, &kept, None, None, &crate::sidebar::Unfolded::default())
            .iter()
            .any(|line| matches!(line, Line::Session(s, _) if s.id == "open"))
    );
    assert_eq!(columns(&listed, None, false, 300).concat().len(), 1);

    let asks = Session { state: State::NeedsYou, ..open.clone() };
    for back in [session("open", 201, State::Closed), session("open", 100, State::Working), asks] {
        let mut kept = kept.clone();
        assert!(kept.wake(&[Arc::new(back)]) && kept.archived.is_empty());
    }
    kept.archive(&open, 300);
    assert!(kept.archived.is_empty(), "a second time brings it back");
}

#[test]
fn a_session_that_works_or_needs_the_person_cannot_be_archived() {
    let mut kept = Kept::default();
    kept.archive(&session("a", 1, State::Working), 2);
    kept.archive(&Session { failed: Some("made up".into()), ..session("b", 1, State::Closed) }, 2);
    kept.archive(&Session { agents_working: 1, ..session("d", 1, State::Ready) }, 2);
    assert_eq!(kept, Kept::default());
    kept.archive(&session("c", 9, State::Closed), 2);
    assert_eq!(kept.archived["c"], 9, "a teammate's clock can be ahead");
}

#[test]
fn a_session_that_finished_out_of_sight_is_unread_until_it_works_again() {
    let mut kept = Kept::default();
    let at = |state| ["seen", "a", "b"].map(|id| Arc::new(session(id, 1, state)));
    let theirs = |state| [Arc::new(Session { computer: Some("Studio".into()), ..session("theirs", 1, state) })];
    let (busy, free) = (at(State::Working), at(State::Ready));
    assert!(
        !kept.notice(&[], &free, None, true) && !kept.notice(&free, &busy, None, true),
        "only an end of work counts"
    );
    assert!(
        !kept.notice(&theirs(State::Working), &theirs(State::Ready), None, true),
        "a teammate's work is not this person's"
    );
    assert!(!kept.notice(&busy, &at(State::Unknown), None, true), "its agent is silent, so nobody knows");
    let silent = at(State::Unknown).map(|one| Arc::new(Session { was: Some(State::Working), ..(*one).clone() }));
    assert!(kept.clone().notice(&silent, &free, None, true), "it finished while its agent was silent");
    assert!(kept.notice(&busy, &free, Some("seen"), true));
    assert_eq!(kept.unread.iter().collect::<Vec<_>>(), ["a", "b"]);

    kept.mark(&free[1]);
    kept.mark(&free[0]);
    assert_eq!(kept.unread.iter().collect::<Vec<_>>(), ["b", "seen"]);
    assert!(kept.notice(&free, &busy, None, true) && kept.unread.is_empty(), "the ring says enough");
    kept.mark(&busy[0]);
    assert!(kept.unread.is_empty());

    kept.mark(&free[0]);
    kept.archive(&free[0], 2);
    assert!(kept.unread.is_empty(), "the archive takes the mark away");
}

#[test]
fn a_session_that_finished_behind_another_app_is_unread_until_the_person_is_back() {
    let at = |state| [Arc::new(session("open", 1, state))];
    let mut kept = Kept::default();
    assert!(kept.notice(&at(State::Working), &at(State::Ready), Some("open"), false) && kept.unread.contains("open"));
    assert!(kept.back(Some("open")) && kept.unread.is_empty());

    kept.mark(&at(State::Ready)[0]);
    assert!(!kept.back(Some("open")) && kept.unread.contains("open"), "the person set this one");

    kept.notice(&at(State::Ready), &at(State::Working), Some("open"), false);
    kept.notice(&at(State::Working), &at(State::Ready), Some("open"), false);
    assert!(!kept.back(None) && kept.unread.contains("open"), "another page is on screen");
}

#[test]
fn the_person_changes_what_every_device_shows_and_an_older_word_of_the_engine_waits() {
    let mut kept = Kept::default();
    kept.names.insert("session:@1/b".into(), "Cart".into());
    let before = kept.three();
    kept.rename(&session("session:@1/b", 1, State::Closed), "");
    kept.archive(&session("session:a", 1, State::Closed), 5);
    kept.move_to(&session("session:a", 1, State::Closed), "blog");
    let marks = kept.marks_since(&before);
    assert_eq!(
        marks,
        [
            ("session:@1/b".into(), Marked::Name(None)),
            ("session:a".into(), Marked::Project(Some("blog".into()))),
            ("session:a".into(), Marked::Archived(Some(5))),
        ]
    );
    kept.sent(4);
    let old = SessionMarks {
        names: BTreeMap::from([("session:@1/b".into(), "Cart".into())]),
        changes: 3,
        ..Default::default()
    };
    assert!(!kept.take(&old), "it was read before the change");
    let new = SessionMarks { changes: 4, ..old };
    assert!(kept.take(&new) && kept.names["session:@1/b"] == "Cart" && kept.archived.is_empty());
}

#[test]
fn an_empty_name_brings_the_title_back() {
    let (mut kept, old) = (Kept::default(), session("a", 1, State::Ready));
    let title = |kept: &Kept| kept.named(&[Arc::new(old.clone())])[0].title.clone();
    kept.rename(&old, "  My\nname ");
    assert_eq!(title(&kept), "My name");
    kept.rename(&old, "password=zebrafish1");
    assert!(!title(&kept).contains("zebrafish1"));
    kept.rename(&old, " ");
    assert_eq!((title(&kept).as_str(), kept.names.len()), ("a", 0));
}

#[test]
fn it_is_written_whole_and_a_damaged_file_is_put_aside() {
    let folder = std::env::temp_dir().join(format!("agentmind-kept-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(FILE);
    assert_eq!(read::<Kept>(&path), Kept::default());
    let mut kept = Kept::default();
    kept.pin("a");
    kept.pin("b");
    kept.archive(&session("c", 1, State::Ready), 7);
    write(&path, &kept).unwrap();
    assert_eq!(read::<Kept>(&path), kept);
    fs::write(&path, "{\"pinned\":[\"a\"").unwrap();
    assert_eq!(read::<Kept>(&path), Kept::default());
    assert!(!path.exists() && folder.join("sessions.damaged").exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_was_kept_stays_with_the_chat() {
    let mut kept = Kept { pinned: ["x", "a", "y"].map(String::from).into(), ..Kept::default() };
    kept.names.insert("a".into(), "Coupons".into());
    kept.unread.insert("a".into());
    kept.archived.insert("a".into(), 5);
    let chat = [Arc::new(Session { earlier: vec!["b".into(), "a".into()], ..session("c", 9, State::Ready) })];
    kept.fold("b");
    assert!(kept.follow(&chat) && !kept.follow(&chat));
    assert!(kept.folded.contains("c") && !kept.folded.contains("b"));
    assert_eq!(
        (kept.pinned.join(" "), kept.names["c"].as_str(), kept.unread.contains("c"), kept.archived.len()),
        ("x c y".into(), "Coupons", true, 0)
    );
    kept.forget(&["c".into(), "b".into()]);
    assert_eq!(kept, Kept { pinned: ["x", "y"].map(String::from).into(), ..Kept::default() });
}

#[test]
fn a_project_keeps_its_pin_when_it_gets_another_name() {
    let of = |id: &str, project: &str| Arc::new(Session { project: project.into(), ..session(id, 1, State::Closed) });
    let mut kept = Kept::default();
    kept.pin(&project_pin("shop"));
    kept.pin("a");
    kept.fold("shop");
    let before = [of("a", "shop"), of("b", "blog")];
    assert!(!kept.moved(&before, &before));
    assert!(!kept.moved(&before, &[of("a", "me/shop"), of("c", "shop")]), "somebody still works under the old name");
    assert!(!kept.moved(&before, &[of("b", "blog")]), "its sessions are gone, and nobody knows a new name");
    assert!(kept.moved(&before, &[of("a", "me/shop"), of("b", "blog")]));
    assert_eq!(
        (&kept.pinned[..], &kept.folded),
        (&[project_pin("me/shop"), "a".into()][..], &["me/shop".into()].into())
    );
    assert!(kept.moved(&[of("a", "me/shop"), of("b", "blog")], &[of("a", "blog"), of("b", "blog")]));
    assert_eq!((&kept.pinned[..], kept.folded.len()), (&[project_pin("blog"), "a".into()][..], 0));
}

#[test]
fn of_two_savings_the_last_one_is_the_newest_in_any_order() {
    let (old, new) = (newest("made-up.json", &1), newest("made-up.json", &2));
    assert_eq!([new(), old()], [Some(2.into()), Some(2.into())]);
}

#[test]
fn a_moved_session_is_shown_in_the_chosen_project_only() {
    let of = |id: &str, project: &str| Arc::new(Session { project: project.into(), ..session(id, 1, State::Closed) });
    let mut kept = Kept::default();
    // Listed in two projects, it stands once in the chosen one.
    let all = [of("a", "home"), of("a", "other"), of("b", "blog")];
    kept.move_to(&all[0], "blog");
    let named = kept.named(&all);
    assert_eq!(
        named.iter().map(|s| (s.project.as_str(), s.own_project())).collect::<Vec<_>>(),
        [("blog", "home"), ("blog", "blog")]
    );
    assert_eq!(kept.named(&named), named, "twice is once");
    kept.move_to(&all[0], "home");
    assert!(kept.projects.is_empty(), "back to its own");

    kept.move_to(&all[0], "blog");
    assert!(kept.moved(&all, &[of("a", "home"), of("b", "me/blog")]));
    assert_eq!(kept.projects["a"], "me/blog", "the chosen one follows its new name");
    let chat = [Arc::new(Session { earlier: vec!["a".into()], ..(*of("c", "home")).clone() })];
    assert!(kept.follow(&chat) && kept.projects["c"] == "me/blog");
    assert!(!kept.known(&[of("b", "me/blog")], &[]) && kept.known(&[], &["home".into()]), "nobody has it any more");
    kept.move_to(&chat[0], NO_PROJECT);
    assert!(!kept.known(&[], &[]));
    kept.forget(&["c".into()]);
    assert_eq!(kept, Kept::default());
}

#[test]
fn what_is_new_is_told_after_an_update_and_not_on_a_first_installation() {
    let after = |news: &str, first: bool| {
        let mut kept = Kept { news: news.into(), ..Kept::default() };
        kept.begin(first);
        kept.has_news()
    };
    assert!(!after("", true));
    assert!(after("", false), "0.8.9 kept nothing");
    assert!(after("0.8.0", false));
    assert!(!after(VERSION, false), "seen");
    assert!(!after("99.0.0", false), "an older one was put back");
    assert!(!Kept::default().has_news());
}
