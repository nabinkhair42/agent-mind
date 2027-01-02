use super::*;

fn session(project: &str, at: i64, computer: Option<&str>) -> Arc<Session> {
    Arc::new(Session { project: project.into(), at, computer: computer.map(Into::into), ..Default::default() })
}

fn listed() -> Vec<(String, String)> {
    ["github.com/acme/api", "github.com/acme/shop", "tax-2026"]
        .map(|name| (format!("project:{name}"), name.to_string()))
        .to_vec()
}

fn only(ids: &[&str]) -> Shared {
    Shared::Projects(ids.iter().map(|id| format!("project:github.com/{id}")).collect())
}

#[test]
fn the_newest_used_comes_first_with_its_sessions_and_those_of_other_devices_count_not() {
    let all = [
        session("github.com/acme/shop", 10, None),
        session("tax-2026", 30, None),
        session("github.com/acme/shop", 20, None),
        session("github.com/acme/api", 99, Some("2")),
    ];
    let shown: Vec<_> = ordered(listed(), &all).into_iter().map(|p| (p.shown.clone(), sessions(&p))).collect();
    assert_eq!(
        shown,
        [
            ("tax-2026".into(), Some("1 session".into())),
            ("acme/shop".into(), Some("2 sessions".into())),
            ("acme/api".into(), None),
        ]
    );
}

#[test]
fn the_button_says_what_it_shares_and_waits_for_a_choice() {
    assert_eq!(verb(&only(&[])), ("Share".into(), false));
    assert_eq!(verb(&only(&["acme/shop"])), ("Share 1 project".into(), true));
    assert_eq!(verb(&only(&["acme/shop", "acme/api"])), ("Share 2 projects".into(), true));
    assert_eq!(verb(&Shared::Everything), ("Share everything".into(), true));
}

#[test]
fn a_device_says_what_it_gets() {
    assert_eq!(gets(None), "Gets nothing yet");
    assert_eq!(gets(Some(&only(&[]))), "Gets nothing yet");
    assert_eq!(gets(Some(&only(&["acme/shop", "acme/api"]))), "Gets 2 projects");
    assert_eq!(gets(Some(&Shared::Everything)), "Gets everything");
}

#[test]
fn everything_shares_something_and_an_empty_choice_nothing() {
    assert!(!shares_something(None));
    assert!(!shares_something(Some(&only(&[]))));
    assert!(shares_something(Some(&only(&["acme/shop"]))));
    assert!(shares_something(Some(&Shared::Everything)));
}

#[test]
fn taking_a_project_away_says_that_what_was_sent_stays() {
    let projects = ordered(listed(), &[]);
    let kept = |before: Option<&Shared>, now: &Shared| kept_there(before, now, &projects, "Ben's PC");
    let (shop, both) = (only(&["acme/shop"]), only(&["acme/shop", "acme/api"]));
    assert_eq!(kept(None, &shop), None);
    assert_eq!(kept(Some(&shop), &both), None);
    assert_eq!(kept(Some(&both), &Shared::Everything), None);
    assert_eq!(kept(Some(&both), &shop).as_deref(), Some("What Ben's PC got of acme/api stays there."));
    assert_eq!(kept(Some(&both), &only(&[])).as_deref(), Some("What Ben's PC got of 2 projects stays there."));
    assert_eq!(
        kept(Some(&Shared::Everything), &shop).as_deref(),
        Some("What Ben's PC got of the other projects stays there.")
    );
}

#[test]
fn the_search_keeps_the_names_with_every_word() {
    let projects = ordered(listed(), &[]);
    let names = |typed| matching(&projects, typed).into_iter().map(|p| p.shown.as_str()).collect::<Vec<_>>();
    assert_eq!(names("ACME shop"), ["acme/shop"]);
    assert_eq!(names("github.com/acme/shop"), ["acme/shop"], "the whole name too");
    assert_eq!(names(""), ["acme/api", "acme/shop", "tax-2026"]);
}

#[test]
fn a_project_has_its_short_name_unless_another_one_looks_the_same() {
    let listed = ["github.com/acme/shop", "gitlab.com/acme/shop", "github.com/acme/api"]
        .map(|name| (format!("project:{name}"), name.to_string()))
        .to_vec();
    let shown: Vec<_> = ordered(listed, &[]).into_iter().map(|p| p.shown).collect();
    assert_eq!(shown, ["github.com/acme/shop", "gitlab.com/acme/shop", "acme/api"]);
}

#[test]
fn the_question_says_what_it_gets_now() {
    assert_eq!(about(true, None), format!("It is connected. It sees nothing until you choose. {CAN}"));
    assert_eq!(about(false, None), format!("It gets nothing yet. {CAN}"));
    assert_eq!(about(false, Some(&only(&[]))), format!("It gets nothing yet. {CAN}"));
    assert_eq!(about(false, Some(&only(&["acme/shop", "acme/api"]))), format!("It gets 2 projects now. {CAN}"));
    assert_eq!(about(false, Some(&Shared::Everything)), format!("It gets everything now. {CAN}"));
}

#[test]
fn it_asks_once_for_a_new_device_and_never_for_one_from_before() {
    let device =
        |id: &str| Computer { id: id.into(), name: format!("{id} PC"), synced_at: String::new(), online: true };
    let mut looked = BTreeSet::new();
    let team = || vec![device(HERE), device("ben")];
    assert_eq!(not_looked_at(team(), &mut looked).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["ben"]);
    assert!(not_looked_at(team(), &mut looked).is_empty(), "once for each");
    assert!(asks(&Ok(None)), "nobody chose yet");
    assert!(!asks(&Ok(Some(Shared::Everything))), "connected before 0.9.2");
    assert!(!asks(&Ok(Some(Shared::nothing()))), "closed without sharing");
    assert!(!asks(&Err("cannot be read".into())));
}
