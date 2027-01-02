use super::*;
use crate::graph::State;

fn party(id: &str) -> Party {
    Party { session: format!("session:{id}"), title: format!("Work {id}"), ..Party::default() }
}

fn said(first: bool, words: &str) -> Said {
    Said { id: 1, first, words: words.into(), at: 0, state: "Read", end: false, queued: false }
}

fn one(id: &str, state: &str, last_at: i64) -> Exchange {
    Exchange {
        id: id.into(),
        key: id.into(),
        question: id.starts_with("ask:"),
        began: party("a"),
        other: party("@2/b"),
        state: state.into(),
        why: String::new(),
        open: true,
        closed: false,
        began_at: 0,
        last_at,
        said: vec![said(true, "Which port,\nit's 80?")],
        done: None,
    }
}

fn session(id: &str) -> Arc<Session> {
    let title = format!("Named {id}");
    Arc::new(Session { title, ..crate::kept::tests::session(&format!("session:{id}"), 0, State::Ready) })
}

#[test]
fn each_state_has_its_words() {
    let says = |id: &str, state: &str, closed| {
        let one = Exchange { closed, ..one(id, state, 0) };
        (self::state(&one).to_string(), goes_on(&one))
    };
    for (state, shown, lives) in [
        ("Waiting", "Waits", true),
        ("Taken", "Waits", true),
        ("Working", "Works", true),
        ("Needs its person", "Needs you", true),
        ("Answered", "Done", false),
        ("Stopped", "Failed", false),
        ("Failed", "Failed", false),
        ("Refused", "Failed", false),
        ("Removed", "Failed", false),
    ] {
        assert_eq!(says("tell:4", state, false), (shown.into(), lives));
    }
    let asked = [("Taken", true), ("Unanswered", false), ("Answered", false)]
        .map(|(state, closed)| says("ask:4", state, closed).0);
    assert_eq!(asked, ["Stopped", "Unanswered", "Answered"]);
    assert_eq!(says("tell:4", "Working", true), ("Works".into(), true), "what runs goes on");
    let done = crate::app::Done { said: "Pushed.\n\n**All** of `it`.".into(), ..Default::default() };
    assert_eq!(last(&Exchange { done: Some(done), ..one("tell:4", "Answered", 0) }), "Pushed. All of it.");
    let failed = Exchange { why: "its device is offline".into(), ..one("tell:4", "Failed", 0) };
    assert_eq!([last(&failed), last(&one("ask:4", "Waiting", 0))], ["Its device is offline.", "Which port, it's 80?"]);
}

#[test]
fn both_sides_read_who_began_and_what_goes_on_comes_first() {
    // On its own device the second session has no number of a device before its id, and the first one has.
    let (mac, pc) = (session("a"), session("b"));
    let there = |id| Exchange { began: party("@1/a"), other: party("b"), ..one(id, "Waiting", 0) };
    for (id, words) in [("ask:4", ["Asked", "Asked by"]), ("tell:4", ["Work for", "Work from"])] {
        assert_eq!([began(&one(id, "", 0), &mac), began(&there(id), &pc)], words);
        assert_eq!([&*other(&one(id, "", 0), &mac).title, &other(&there(id), &pc).title], ["Work @2/b", "Work @1/a"]);
    }
    let all = vec![
        one("ask:1", "Answered", 30),
        one("tell:2", "Working", 10),
        one("tell:3", "Failed", 40),
        one("ask:4", "Waiting", 20),
        one("tell:2", "Working", 10),
    ];
    assert_eq!(
        arrange(all).iter().map(|one| one.id.as_str()).collect::<Vec<_>>(),
        ["ask:4", "tell:2", "tell:3", "ask:1"]
    );
}

#[test]
fn a_line_in_the_conversation_finds_its_exchange() {
    let other = |id: &str| Exchange { key: "ask:4@mac".into(), other: party(id), ..one("ask:4", "Waiting", 0) };
    let all = [other("c"), one("ask:4", "Waiting", 0), one("tell:5", "Working", 0)];
    let key = |found: Option<&Exchange>| found.map(|one| one.other.session.clone());
    assert_eq!(key(numbered(&all, "ask:4", Some("session:b"))), Some("session:@2/b".into()));
    assert_eq!(key(numbered(&all, "ask:4@c", None)), Some("session:c".into()));
    assert_eq!(key(numbered(&all, "ask:9", None)), None);
    let step = |verb, to: &str, says: &str| {
        let step = talk::Talk { verb, to: to.into(), says: says.into() };
        of_step(&all, &session("a"), &step).map(|one| one.id.clone())
    };
    assert_eq!(step(Verb::Ask, "b", "Which port, it’s 80?"), Some("ask:4".into()));
    assert_eq!(step(Verb::Ask, "b", "Which port, i…"), Some("ask:4".into()), "it was cut");
    assert_eq!(step(Verb::Ask, "b", "Which port"), None);
    assert_eq!([step(Verb::Reply, "tell:5", "Yes"), step(Verb::Find, "tell:5", "")], [Some("tell:5".into()), None]);
}

#[test]
fn a_card_says_who_waits_for_whom() {
    let all = [session("a"), session("@2/b")];
    let says = |waits| waits_of(waits, &all);
    fn waits_of(waits: Waits, all: &[Arc<Session>]) -> Option<String> {
        super::waits(&Session { waits: Some(waits), ..Session::default() }, all)
    }
    assert_eq!(says(Waits::For("session:@2/b".into())), Some("Waits for Named @2/b".into()));
    assert_eq!(says(Waits::By("session:a".into())), Some("Awaited by Named a".into()));
    assert_eq!(says(Waits::For("session:gone".into())), Some("Waits for another session".into()));
    assert_eq!(super::waits(&all[0], &all), None);
}

#[test]
fn the_tasks_of_a_session_list_what_needs_its_person_first_and_what_is_done_last() {
    let theirs = Exchange { began: party("c"), ..one("tell:9", "Needs its person", 50) };
    let all = [
        one("tell:1", "Answered", 40),
        one("ask:2", "Needs its person", 30),
        one("tell:3", "Working", 10),
        one("tell:4", "Needs its person", 5),
        one("tell:5", "Working", 20),
        theirs,
    ];
    let to = |other: &str, one: Exchange| Exchange { other: party(other), ..one };
    let all = all.map(|one| to(&one.id.replace(':', "-"), one));
    let ids: Vec<_> = tasks(&all, &session("a")).into_iter().map(|(one, _)| one.id.as_str()).collect();
    assert_eq!(ids, ["tell:4", "tell:5", "tell:3", "tell:1"], "no question, and none that another session gave");
}

#[test]
fn a_session_that_got_work_four_times_stands_once_with_the_latest() {
    let all = [
        one("tell:1", "Answered", 10),
        one("tell:2", "Answered", 40),
        one("tell:3", "Failed", 30),
        Exchange { other: party("c"), ..one("tell:4", "Working", 5) },
        one("tell:5", "Answered", 20),
    ];
    let each: Vec<_> = tasks(&all, &session("a")).into_iter().map(|(one, count)| (one.id.as_str(), count)).collect();
    assert_eq!(each, [("tell:4", 1), ("tell:2", 4)]);
}
