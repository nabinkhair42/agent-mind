use super::*;
use crate::board::columns;
use crate::graph::{Latest, State};
use crate::sidebar::{Line, lines};

pub fn session(id: &str, at: i64, state: State) -> Session {
    Session {
        id: id.into(),
        title: id.into(),
        project: "shop".into(),
        at,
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
    }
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
        !lines(&listed, &[], None, None, &crate::sidebar::Unfolded::default())
            .iter()
            .any(|line| matches!(line, Line::Session(s) if s.id == "open"))
    );
    assert_eq!(columns(&listed, None, false, 300).concat().len(), 1);

    let asks = Session { needs_you: Some("permission".into()), ..open.clone() };
    for back in [session("open", 201, State::Finished), session("open", 100, State::Working), asks] {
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
    kept.archive(&Session { failed: Some("made up".into()), ..session("b", 1, State::Finished) }, 2);
    kept.archive(&Session { agents_working: 1, ..session("d", 1, State::Ready) }, 2);
    assert_eq!(kept, Kept::default());
    kept.archive(&session("c", 9, State::Finished), 2);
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
    assert!(kept.follow(&chat) && !kept.follow(&chat));
    assert_eq!(
        (kept.pinned.join(" "), kept.names["c"].as_str(), kept.unread.contains("c"), kept.archived.len()),
        ("x c y".into(), "Coupons", true, 0)
    );
    kept.forget(&["c".into(), "b".into()]);
    assert_eq!(kept, Kept { pinned: ["x", "y"].map(String::from).into(), ..Kept::default() });
}

#[test]
fn a_project_keeps_its_pin_when_it_gets_another_name() {
    let of = |id: &str, project: &str| Arc::new(Session { project: project.into(), ..session(id, 1, State::Finished) });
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
    // Into a project that is there already, and stands open.
    assert!(kept.moved(&[of("a", "me/shop"), of("b", "blog")], &[of("a", "blog"), of("b", "blog")]));
    assert_eq!((&kept.pinned[..], kept.folded.len()), (&[project_pin("blog"), "a".into()][..], 0));
}
