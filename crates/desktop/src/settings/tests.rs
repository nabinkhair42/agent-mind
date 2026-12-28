use super::*;
use crate::app::Who;
use crate::graph::State;

#[test]
fn a_name_is_neither_empty_nor_too_long() {
    assert_eq!(name_problem(" Studio Mac "), None);
    assert_eq!(name_problem(&"ü".repeat(MAX_NAME)), None);
    assert!(name_problem(" \t").is_some());
    assert!(name_problem(&"ü".repeat(MAX_NAME + 1)).unwrap().contains("61"));
}

#[test]
fn a_computer_says_whether_it_can_be_reached() {
    let one = |id: &str, name: &str, synced_at: &str| Computer {
        id: id.into(),
        name: name.into(),
        synced_at: synced_at.into(),
        online: false,
        mine: false,
    };
    let now = 1_772_323_500; // 2026-03-01T00:05:00Z
    let all = [
        one("a", "Laptop", "2026-03-01T00:04:30.000Z"),
        one("b", "Office PC", ""),
        one("c", "Studio Mac", "2026-02-28T21:05:00.000Z"),
        one("d", "Studio Mac", ""),
    ];
    assert_eq!(
        [
            (0, Link::Online),
            (1, Link::Connecting),
            (1, Link::FirstSync(0)),
            (1, Link::FirstSync(40)),
            (2, Link::Offline),
            (2, Link::Disconnected),
            (2, Link::DisconnectedThere),
            (3, Link::Removed)
        ]
        .map(|(ix, link)| status(&all[ix], &link, now))
        .each_ref()
        .map(|(word, note)| (*word, note.as_str())),
        [
            ("Online", "Synced just now"),
            ("Connecting", "Never synced"),
            ("Online", "Getting its sessions"),
            ("Online", "Getting its sessions, 40%"),
            ("Offline", "Synced 3 h ago"),
            ("Disconnected", "Synced 3 h ago"),
            ("Disconnected", "Press Reconnect on that device."),
            ("Removed", "Studio Mac no longer knows this device. Ask for a new invite."),
        ]
    );
    assert_eq!(
        [seconds("1970-01-01T00:00:01.000Z"), seconds("2024-02-29T12:00:00.000Z"), seconds("soon")],
        [Some(1), Some(1_709_208_000), None]
    );
}

#[test]
fn a_folder_says_how_much_room_it_takes() {
    assert_eq!(
        [0, 999_999, 1_000_000, 312_900_000, 1_240_000_000].map(room),
        ["Less than 1 MB", "Less than 1 MB", "1 MB", "312 MB", "1.2 GB"]
    );
    let folder = std::env::temp_dir().join(format!("agentmind-room-{}", std::process::id()));
    fs::create_dir_all(folder.join("inner")).unwrap();
    fs::write(folder.join("a"), [0; 10]).unwrap();
    fs::write(folder.join("inner/b"), [0; 5]).unwrap();
    assert_eq!(folder_size(&folder).unwrap(), 15);
    fs::remove_dir_all(&folder).unwrap();
    assert!(folder_size(&folder).is_err());
}

#[test]
fn an_invite_counts_down_and_keeps_its_secret() {
    let left = |secs| time_left(Duration::from_secs(secs));
    assert_eq!(
        [left(0), left(1), left(541)].map(Option::unwrap),
        ["10 minutes left", "10 minutes left", "Less than a minute left"]
    );
    assert_eq!((left(540).unwrap().as_str(), left(600), left(900)), ("1 minute left", None, None));
    assert_eq!(beginning(&format!("agentmind-{}", "x".repeat(300))).chars().count(), 25);
    assert_eq!(beginning("short"), "…");
}

#[test]
fn who_joins_whom_is_told_before_anybody_types() {
    let says = |here, there, removed, start: &str, end: &str| {
        let all = sharing(here, there, removed);
        assert!(all.starts_with(start) && all.ends_with(end), "{here} and {there}: {all}");
    };
    let gone = "see each other's sessions.";
    says(1, 1, 0, "The two devices will", gone);
    says(1, 4, 0, "This device joins a team of 4. All", gone);
    says(3, 1, 0, "The other device joins your team of 3. All", gone);
    says(3, 4, 0, "Both devices already have a team.", "Two different teams cannot be connected.");
    // Removals come along, and matter only to a team.
    says(1, 1, 2, "The two devices will", gone);
    says(3, 1, 2, "The other device joins", gone);
    says(1, 4, 1, "This device joins", "Devices that you removed before will be out of that team.");
    says(3, 4, 2, "Both devices already", "Devices that you removed before will be out of that team.");
}

#[test]
fn looking_and_connecting_say_what_to_do_next() {
    let secs = Duration::from_secs;
    let there = |text: &str| text.starts_with("Press \"Look for devices\"");
    let searching = |found, waited, blocked| searching(Search { found, waited, blocked });
    assert!(there(searching(false, secs(14), true)) && searching(true, secs(60), true).starts_with("Press Connect"));
    assert_eq!(searching(false, secs(15), false), "No device found yet. Use an invite instead.");
    assert!(searching(false, secs(15), true).starts_with("Allow AgentMind in "));
    assert_eq!(digits("482913"), ("482 913".into(), "4, 8, 2, 9, 1, 3".into()));
    assert_eq!(digits("482 913").0, "482 913");

    let before = [Step::Looking, Step::Calling("a".into()), Step::Typing { here: 1, there: 1, removed: 0, wrong: 0 }];
    assert!(before.iter().all(|step| outcome(step).is_none()));
    let connected = |names: &[&str]| {
        outcome(&Step::Connected { dropped: names.iter().map(|name| name.to_string()).collect() }).unwrap().unwrap()
    };
    assert_eq!(connected(&[]), "Connected.");
    assert_eq!(
        connected(&["Cy's laptop"]),
        "Connected. Cy's laptop is out of the team, because another device had removed it."
    );
    assert_eq!(
        connected(&["A", "B", "C"]),
        "Connected. A, B and C are out of the team, because another device had removed them."
    );
    assert!(outcome(&Step::Failed(Why::WrongCode)).unwrap().is_err_and(|why| why.contains("Nothing was shared")));
    assert!(
        over(&Over::Time).is_ok()
            && over(&Over::Attempts).is_err()
            && over(&Over::Broken("Made up.".into())).unwrap_err().ends_with("Made up.")
    );
}

fn session(id: &str, blocked: bool) -> Arc<Session> {
    Arc::new(Session {
        id: id.into(),
        title: format!("Fix {id}"),
        project: "acme/shop".into(),
        at: 0,
        agent: Some(Agent::Claude),
        state: State::Ready,
        blocked: blocked.then(|| "made up".into()),
        ..Default::default()
    })
}

#[test]
fn the_latest_archived_session_is_first() {
    let mut sessions = ["a", "b", "c", "d"].map(|id| session(id, false));
    let far = Arc::get_mut(&mut sessions[0]).unwrap();
    (far.computer, far.project) = (Some("Ben's PC".into()), "local/blog".into());
    let here = sessions[1].project.clone();
    let when = BTreeMap::from([("a".into(), 5), ("b".into(), 9), ("d".into(), 5), ("gone".into(), 7)]);
    let show = |wanted: Wanted| {
        archived(&sessions, &when, &wanted).iter().map(|(s, at)| format!("{} {at}", s.id)).collect::<Vec<_>>()
    };
    let ids = |words| show(Wanted { words, ..Wanted::default() });
    assert_eq!(show(Wanted { project: Some(&here), ..Wanted::default() }), ["b 9", "d 5"]);
    assert_eq!(show(Wanted { computer: Some("Ben's PC"), ..Wanted::default() }), ["a 5"]);
    assert!(show(Wanted { computer: Some(HERE), project: Some("local/blog"), ..Wanted::default() }).is_empty());
    assert_eq!(ids(""), ["b 9", "a 5", "d 5"]);
    assert_eq!(ids(" SHOP  fix d "), ["d 5"]);
    assert!(ids("shop cart").is_empty(), "every word must match");
    assert_eq!([since("Archived", 100, 130), since("Archived", 100, 7300)], ["Archived just now", "Archived 2 h ago"]);
}

#[test]
fn the_import_says_how_far_it_is_and_what_it_found() {
    let at = |reading, progress, found| Import { reading, progress, found, ..Import::default() };
    let look = |import: Import| super::look(&import, true);
    assert_eq!(
        [
            at(true, None, None),
            at(true, Some((312, 1204)), None),
            at(true, Some((0, 0)), None),
            at(false, None, Some(0)),
            at(false, None, Some(18)),
            at(false, None, None)
        ]
        .map(look),
        [
            Some("Reading…"),
            Some("312 of 1,204 files"),
            Some("Reading…"),
            Some("Everything was imported already"),
            Some("18 new sessions"),
            None
        ]
        .map(|text| text.map(String::from))
    );
    assert_eq!(super::look(&at(false, None, Some(18)), false), None, "an older answer is no news");

    let agent = |sessions, at| imported(&Imported { agent: Agent::Codex, sessions, at }, 7300);
    assert_eq!([agent(1, None), agent(1204, Some(100))], ["1 session", "1,204 sessions · Imported 2 h ago"]);

    let folder = |n: usize| Unread { folder: format!("~/made-up/{n}"), why: "It is damaged.", files: n };
    assert_eq!(unread(&[]), None);
    assert_eq!(
        unread(&[folder(1)]),
        Some(("1 file could not be read".into(), vec!["~/made-up/1 · It is damaged.".into()]))
    );
    let (files, lines) = unread(&[1, 2, 3, 4, 5].map(folder)).unwrap();
    assert_eq!(
        (files.as_str(), lines.len(), lines[3].as_str()),
        ("15 files could not be read", 4, "And in 2 more folders.")
    );
}

#[test]
fn an_agent_says_what_it_needs() {
    let found = |follow_ups| AgentState::Found { version: "2.1.0".into(), follow_ups };
    let says = |state: AgentState, sessions: &[Arc<Session>]| {
        let all = standing(Agent::Claude, &state, sessions);
        (all.needs.unwrap_or_default(), all.line, all.command.unwrap_or_default())
    };
    let (free, stuck) = (session("a", false), session("a", true));
    assert!(
        absent(Agent::OpenCode, &AgentState::NotFound, std::slice::from_ref(&free)),
        "only another agent was used here"
    );
    assert!(
        !absent(Agent::Claude, &AgentState::NotFound, std::slice::from_ref(&free))
            && !absent(Agent::Codex, &found(FollowUps::Ready), &[])
    );
    let line = |agent| standing(agent, &AgentState::NotFound, &[]).line;
    assert_eq!(line(Agent::Cursor), "Its sessions are shown here. To write to them, install its cursor-agent command.");
    assert_eq!(line(Agent::Grok), "Its sessions are shown here. To write to them, install its grok command.");
    assert_eq!(line(Agent::Copilot), "Ready");
    assert_eq!(line(Agent::Cline), "Its sessions are shown here. Go on with them in Cline.");
    assert_eq!(says(found(FollowUps::Ready), &[]), ("", "Ready".into(), "".into()));
    assert_eq!(says(found(FollowUps::Ready), &[free.clone(), free.clone()]), ("", "Ready".into(), "".into()));
    assert_eq!(
        says(found(FollowUps::Ready), &[free, stuck]),
        ("Restart needed", "Follow-ups reach 1 of 2 open sessions.".into(), "/reload-plugins".into())
    );
    let add_on = |follow_ups| standing(Agent::Claude, &found(follow_ups), &[]).add_on;
    assert_eq!(
        [FollowUps::ModMissing, FollowUps::ModOff, FollowUps::Ready, FollowUps::UpdateNeeded].map(add_on),
        [Some(AddOn::Add), Some(AddOn::SwitchOn), Some(AddOn::Remove), None]
    );
    let new = AgentState::Found { version: "2.1.339".into(), follow_ups: FollowUps::Ready };
    let one = |sessions: &[Arc<Session>]| {
        let all = standing(Agent::Claude, &new, sessions);
        (all.needs, all.command, all.step.unwrap_or_default())
    };
    let waits = "\"Fix a\" starts the add-on when its turn ends, or when you open it again.";
    assert_eq!(one(&[session("a", true)]), (Some("Add-on not started"), None, waits.into()));
    assert_eq!(one(&[session("b", false), session("a", true)]), (None, None, waits.into()), "it works in another one");
    assert!(one(&[session("a", true), session("b", true)]).2.starts_with("\"Fix a\" and 1 more start"));
    let old = "Follow-ups do not reach it, because version 2.1.0 is too old. They need version 2.1.333 or later.";
    assert_eq!(says(found(FollowUps::UpdateNeeded), &[]), ("Update needed", old.into(), "claude update".into()));
    let missing = says(AgentState::NotFound, &[]);
    assert_eq!((missing.0, missing.2.as_str()), ("Not found", "claude --version"));
    assert_eq!(says(AgentState::Failed("made up".into()), &[]), ("Not working", "made up".into(), "".into()));
}

#[test]
fn an_account_says_that_it_is_another_one_again() {
    let login = |id: &str, name: &str, email: &str| Login {
        id: Some(id.into()),
        name: name.into(),
        given: true,
        who: Who { name: "Ana Lee".into(), email: email.into() },
        empty: false,
    };
    let all = [
        login("1", "Home", "ana@home.test"),
        login("2", "New", ""),
        login("3", "Work", "Ana@home.test"),
        login("4", "Other", ""),
    ];
    assert_eq!([0, 1, 2, 3].map(|ix| same_login(&all, ix)), [None, None, Some("Home"), None]);
}
