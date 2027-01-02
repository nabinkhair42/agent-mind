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
    let gone = WHOLE;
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
    assert!(there(searching(false, secs(14), true)) && searching(true, secs(60), true).is_empty());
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

    let agent = |sessions, at| imported(&Imported { agent: Agent::Codex, sessions, at, on: None, found: None }, 7300);
    assert_eq!([agent(1, None), agent(1204, Some(100))], ["1 session", "1,204 sessions · Imported 2 h ago"]);

    // Before the import: what would be read, and the button that says from which agents.
    let here = |sessions| found(&Found { sessions, folder: "~/.made-up".into() });
    assert_eq!([here(Some(87)), here(None)], ["87 sessions · ~/.made-up", "~/.made-up"]);
    assert_eq!(
        [&[][..], &[Agent::Claude], &[Agent::Claude, Agent::Codex]].map(import_from),
        [None, Some("Import from Claude Code".into()), Some("Import from 2 agents".into())]
    );

    let (title, about, verb) = removing(Agent::Claude, Removal { goes: 87, begun: 0, works: 0 }, true).unwrap();
    assert_eq!(
        (title.as_str(), about.as_str(), verb.as_str()),
        (
            "Remove the sessions of Claude Code from AgentMind?",
            "They go from AgentMind, here and on all connected devices. Claude Code keeps its own files, and you can import them again by switching it on.",
            "Remove 87 sessions"
        )
    );
    let (_, about, verb) = removing(Agent::Claude, Removal { goes: 1, begun: 2, works: 1 }, false).unwrap();
    assert!(about.starts_with("They go from AgentMind on this device."), "{about}");
    assert!(about.ends_with(" 2 that you began in AgentMind stay. 1 that works now stays."), "{about}");
    assert_eq!(verb, "Remove 1 session");
    assert_eq!(
        removing(Agent::Claude, Removal { goes: 0, begun: 2, works: 1 }, true),
        Err("Nothing of Claude Code can go now. 2 that you began in AgentMind stay. 1 that works now stays.".into()),
        "no button that removes nothing"
    );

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
    assert_eq!(line(Agent::Cursor), "To write to its sessions, install the cursor-agent command.");
    assert_eq!(line(Agent::Grok), "To write to its sessions, install the grok command.");
    assert_eq!(line(Agent::Copilot), "");
    assert_eq!(line(Agent::Cline), "Go on with its sessions in Cline.");
    assert_eq!(says(found(FollowUps::Ready), &[]), ("", "".into(), "".into()));
    assert_eq!(says(found(FollowUps::Ready), &[free.clone(), free.clone()]), ("", "".into(), "".into()));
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
    let old = "Follow-ups need version 2.1.333 or later.";
    assert_eq!(says(found(FollowUps::UpdateNeeded), &[]), ("Update needed", old.into(), "claude update".into()));
    let missing = says(AgentState::NotFound, &[]);
    assert_eq!((missing.0, missing.2.as_str()), ("Not found", "claude --version"));
    assert_eq!(says(AgentState::Failed("made up".into()), &[]), ("Not working", "made up".into(), "".into()));
}

#[test]
fn a_login_that_is_there_twice_says_so() {
    let login = |email: &str| Login { who: Who { email: email.into(), ..Who::default() }, ..Login::default() };
    let all = ["ana@home.test", "", "Ana@home.test", ""].map(login);
    assert_eq!([0, 1, 2, 3].map(|ix| same_login(&all, ix)), [false, false, true, false]);
}

#[test]
fn a_row_names_a_newer_version_only_when_there_is_one() {
    assert_eq!(version_text("0.146.1", Some("0.180.0")), "0.146.1, 0.180.0 is out");
    assert_eq!(version_text("0.180.0", Some("0.180.0")), "0.180.0");
    assert_eq!(version_text("0.180.0", None), "0.180.0");
}

#[test]
fn the_update_waits_for_working_sessions_and_never_guesses() {
    use crate::app::{HowToUpdate, UpdateFailed};
    let runs = HowToUpdate::Runs(crate::app::UpdateStep::Npm("@openai/codex"));
    let npm = "npm install -g @openai/codex@latest".to_string();
    assert_eq!(offer("0.146.1", Some("0.180.0"), Some(&runs), 0), Offer::Update(npm.clone()));
    assert_eq!(offer("0.180.0", Some("0.180.0"), Some(&runs), 0), Offer::Nothing);
    assert_eq!(offer("0.146.1", None, Some(&runs), 0), Offer::Check(npm.clone()));
    assert_eq!(offer("0.146.1", None, None, 0), Offer::Nothing);
    assert_eq!(offer("0.146.1", Some("0.180.0"), Some(&runs), 2), Offer::Waits(2));
    let by_hand = HowToUpdate::ByHand("winget upgrade Anthropic.ClaudeCode".into());
    assert_eq!(
        offer("2.0.0", Some("2.1.0"), Some(&by_hand), 0),
        Offer::Command("winget upgrade Anthropic.ClaudeCode".into())
    );
    assert_eq!(
        offer("2.0.0", Some("2.1.0"), Some(&HowToUpdate::Unknown("as you installed it")), 0),
        Offer::Note("as you installed it")
    );

    // A new version in a folder of its own waits for nobody.
    let beside = HowToUpdate::Beside(crate::app::UpdateStep::Own(Agent::Claude));
    assert_eq!(offer("2.0.0", Some("2.1.0"), Some(&beside), 3), Offer::Update("claude update".into()));

    let state = |doing: &Doing, offer: &Offer| update_state(doing, offer).map(|(words, _)| words);
    assert_eq!(state(&Doing::Nothing, &Offer::Waits(2)).as_deref(), Some("After 2 sessions are done"));
    let failed = UpdateFailed { why: "The update did not work.".into(), said: String::new(), command: None };
    let failed = Doing::Failed { failed, at: "0.146.1".into() };
    assert_eq!(update_state(&failed, &Offer::Update(npm.clone())), Some(("The update did not work.".into(), true)));
    assert_eq!(update_state(&Doing::Nothing, &Offer::Update(npm)), None);
}

fn ran(from: &str, to: &str, newest: Option<&str>) -> Doing {
    Doing::Ran { from: from.into(), to: to.into(), newest: newest.map(Into::into), said: "done".into() }
}

#[test]
fn a_run_says_quietly_what_it_gave() {
    let state = |doing: &Doing| update_state(doing, &Offer::Nothing);
    assert_eq!(state(&ran("1.0", "1.1", None)), Some(("Updated to 1.1".into(), false)));
    assert_eq!(state(&ran("1.1", "1.1", None)), Some(("Up to date".into(), false)));
    // A stable channel, or a cask some days behind npm, is no failure.
    let stable = ran("2.1.300", "2.1.300", Some("2.1.352"));
    assert_eq!(state(&stable), Some(("It ran, and 2.1.300 is what it gives this device.".into(), false)));
    assert_eq!(said(&stable), Some("done"));
}

#[test]
fn the_state_of_an_update_ends_when_something_new_comes() {
    let stable = ran("2.1.300", "2.1.300", Some("2.1.352"));
    // The same update is not offered again until npm names a later one.
    assert_eq!(settle(&stable, "2.1.300", Some("2.1.352")), stable);
    assert_eq!(settle(&stable, "2.1.300", Some("2.1.360")), Doing::Nothing);
    let updated = ran("1.0", "1.1", Some("1.1"));
    assert_eq!(settle(&updated, "1.1", Some("1.1")), updated);
    assert_eq!(settle(&updated, "1.1", Some("1.2")), Doing::Nothing, "six hours later");
    assert_eq!(settle(&ran("1.0", "1.1", None), "1.2", None), Doing::Nothing, "changed elsewhere");
    assert_eq!(settle(&Doing::Updating, "1.0", Some("9.0")), Doing::Updating);
    let failed = UpdateFailed { why: "No.".into(), said: String::new(), command: None };
    let failed = Doing::Failed { failed, at: "1.0".into() };
    assert_eq!(settle(&failed, "1.0", Some("9.0")), failed);
    assert_eq!(settle(&failed, "1.1", Some("9.0")), Doing::Nothing);

    assert_eq!(opened(&updated), Doing::Nothing);
    assert_eq!(opened(&failed), failed);
    assert_eq!(opened(&Doing::Updating), Doing::Updating);
}

#[test]
fn only_resting_sessions_of_ours_are_let_go_for_an_update() {
    let of = |id: &str, state: State, ours: bool| {
        let mut s = (*session(id, false)).clone();
        (s.agent, s.state, s.ours) = (Some(Agent::Codex), state, ours);
        Arc::new(s)
    };
    let all = [of("a", State::Working, false), of("b", State::Ready, true), of("c", State::Ready, false)];
    let (working, resting) = in_the_way(Agent::Codex, &all);
    assert_eq!(resting, ["b"]);
    assert_eq!(working, if cfg!(windows) { 2 } else { 1 });
    assert_eq!(in_the_way(Agent::Claude, &all), (0, Vec::new()));
}

#[test]
fn the_window_for_updates_lists_only_what_a_click_can_change() {
    use crate::update::ProviderState;
    let update = Offer::Update("codex update".into());
    assert_eq!(window_state(&Doing::Nothing, &update), Some(ProviderState::Out));
    assert_eq!(window_state(&Doing::Updating, &update), Some(ProviderState::Updating));
    let waits = Some(ProviderState::Waits("After 1 session is done".into()));
    assert_eq!(window_state(&Doing::Nothing, &Offer::Waits(1)), waits);
    assert_eq!(window_state(&ran("1.0", "2.0", None), &update), None);
    assert_eq!(window_state(&Doing::Nothing, &Offer::Check("grok update".into())), None);
    assert_eq!(window_state(&Doing::Nothing, &Offer::Command("winget upgrade GitHub.Copilot".into())), None);
}

#[test]
fn without_updates_npm_is_not_asked_and_every_button_checks() {
    use crate::app::{HowToUpdate, UpdateStep};
    let runs = || HowToUpdate::Runs(UpdateStep::Own(Agent::Grok));
    let (newest, how) = asked_of_makers(false, || panic!("npm was asked"), runs);
    assert_eq!((newest.as_deref(), &how), (None, &runs()));
    assert_eq!(offer("2.0.25", newest.as_deref(), Some(&how), 0), Offer::Check("grok update".into()));
    assert_eq!(asked_of_makers(true, || Some("2.1.0".into()), runs).0.as_deref(), Some("2.1.0"));
}

#[test]
fn an_older_copy_in_another_folder_is_said_quietly() {
    assert_eq!(
        older_note(&("0.146.1".into(), "~/.npm-global/bin".into())),
        "An older one, 0.146.1, is still in ~/.npm-global/bin. Your terminal may start that one."
    );
}

#[test]
fn the_command_to_copy_stands_only_where_the_button_cannot_update() {
    let state = AgentState::Found { version: "2.1.300".into(), follow_ups: crate::app::FollowUps::UpdateNeeded };
    let standing = || standing(Agent::Claude, &state, &[]);
    assert_eq!(standing().command.as_deref(), Some("claude update"));
    for offer in [Offer::Update("claude update".into()), Offer::Check("claude update".into()), Offer::Waits(1)] {
        let said = standing().by_button(&offer);
        assert_eq!((said.command, said.step.as_deref()), (None, Some("Update it, then restart its open sessions.")));
        assert!(said.line.starts_with("Follow-ups need version"));
    }
    let by_hand = Offer::Command("winget upgrade Anthropic.ClaudeCode".into());
    assert_eq!(standing().by_button(&by_hand), standing());
}
