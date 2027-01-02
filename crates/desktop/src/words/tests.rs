use super::queue::held_back;
use super::*;
use crate::app::{
    ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_STARTING, Allowance, Blocked, Followup, Login, REFUSED, Span, Way, Who, Whose,
};
use crate::graph::{Coming, Ended, Removed, Rights};
use std::sync::Arc;

#[test]
fn money_and_what_is_left_read_naturally() {
    assert_eq!([0, 1, 5000, 12_400_000, 1_204_499_999].map(money), ["$0.00", "<$0.01", "$0.01", "$12.40", "$1,204.50"]);
    assert_eq!(
        [0, 25_000, 2_500_000, 250_000_000, 2_500_000_000].map(money_short),
        ["$0", "$0.025", "$2.50", "$250", "$2.5k"]
    );
    assert_eq!(
        [0, 300, 10_080, 43_200, 60, 45].map(span),
        ["Spending limit", "5 hours", "Week", "30 days", "1 hour", "45 min"]
    );
    let now = 1_800_000_000;
    let window = |minutes, used, after: i64, at: &str| Span { minutes, used, until: Some((now + after, at.into())) };
    let five = window(300, Some(62), 3600, "2027-01-15 14:05");
    let week = window(10_080, Some(31), 3 * 86_400, "2027-01-22 09:00");
    assert_eq!([&five, &week].map(|w| used(w, now)), ["62% used, new at 14:05", "31% used, new on Friday"]);
    assert_eq!(used(&window(43_200, Some(5), 20 * 86_400, "2027-02-04 09:00"), now), "5% used, new on 4 Feb");
    let mut both = Allowance { agent: Agent::Claude, account: None, at: now - 60, windows: vec![five, week] };
    assert_eq!(left(&both, now).unwrap(), "5 hours 62%, week 31% used");
    (both.at, both.windows[0].used) = (now - 3 * 3600, None);
    assert_eq!(
        (left(&both, now).unwrap().as_str(), used(&both.windows[0], now).as_str()),
        ("Week 31% used · 3 h ago", "Began anew, not known yet")
    );
    both.windows.truncate(1);
    assert_eq!(left(&both, now), None, "nobody knows");
}

#[test]
fn a_card_that_was_never_told_says_no_time() {
    let never = Allowance { agent: Agent::Claude, account: None, at: 0, windows: Vec::new() };
    assert_eq!(told(&never, 1_800_000_000), None);
}

#[test]
fn context_can_have_a_total_or_a_fill_without_a_breakdown() {
    let mut usage = crate::app::Usage::default();
    assert_eq!(context_summary(&usage), None);
    usage.total.fresh = 50;
    assert_eq!(context_summary(&usage).as_deref(), Some("This session: 50 tokens"));
    usage.total.fresh = 0;
    usage.window = Some(Window { used: 50, size: Some(100) });
    assert_eq!(context_summary(&usage), Some(window(usage.window.as_ref().unwrap())));
}

#[test]
fn a_number_of_tokens_is_short_and_never_rounds_to_a_thousand() {
    let short = [
        0,
        950,
        999,
        1000,
        1234,
        9949,
        9950,
        84_210,
        999_499,
        999_500,
        1_234_567,
        12_000_000,
        999_600_000,
        3_000_000_000,
    ]
    .map(tokens);
    assert_eq!(
        short,
        ["0", "950", "999", "1k", "1.23k", "9.95k", "9.95k", "84.2k", "999k", "1M", "1.23M", "12M", "1B", "3B"]
    );
    assert_eq!(
        [99_960, 100_000, 1_640_000_000, 1_864_947_947, 5_000_000_000_000].map(tokens),
        ["100k", "100k", "1.64B", "1.86B", "5000B"]
    );
    assert_eq!([share(1, 1), share(556, 1000), share(1, 9000), share(0, 0)], ["100.0%", "55.6%", "<0.1%", "0.0%"]);
    assert_eq!(full(&Window { used: 84_210, size: Some(200_000) }), Some(42));
    assert_eq!(window(&Window { used: 84_210, size: Some(200_000) }), "Context window: 42% · 84.2k of 200k");
    assert_eq!(
        [
            time("2026-01-02 14:00", "2026-01-02"),
            time("2026-01-01 14:00", "2026-01-02"),
            time("2026-01-02", "2026-01-02"),
            time_short("2026-01-01 14:00")
        ],
        ["14:00", "1 Jan, 14:00", "2 Jan", "14:00"]
    );
    assert_eq!([full(&Window { used: 5, size: None }), full(&Window { used: 9, size: Some(3) })], [None, Some(100)]);
}

#[test]
fn nobody_loses_work_with_a_worktree_unasked() {
    let words =
        |files, commits, branch: Option<&str>| removing(&Left { files, commits, branch: branch.map(String::from) });
    let after = "This deletes its folder, with the files that git ignores. The session stays.";
    assert_eq!(words(0, 0, Some("me/a")), format!("All work in it is committed and on another branch. {after}"));
    assert_eq!(
        words(1, 2, Some("me/a")),
        format!(
            "1 file in it is not committed, and it will be lost. 2 commits are on no other branch. They will stay on me/a. {after}"
        )
    );
    assert_eq!(words(0, 1, None), format!("1 commit is on no branch, and will be lost. {after}"));
}

#[test]
fn a_refusal_reads_as_sentences() {
    assert_eq!(refusal("codex refused: it was closed"), "Not delivered. Codex refused: it was closed.");
    assert_eq!([refusal("Try later."), refusal("")], ["Not delivered. Try later.", "Not delivered."]);
    // It would contradict the reason.
    assert_eq!(
        refusal("It waited there for 6 days, and can still arrive."),
        "It waited there for 6 days, and can still arrive."
    );
}

#[test]
fn a_follow_up_for_another_computer_says_where_it_is_and_what_can_be_done() {
    let away = |way| Followup {
        id: 1,
        text: "hi".into(),
        sending: way == Way::Leaving,
        editable: way == Way::Here,
        to: Some(("Ben".into(), way)),
        until: (way == Way::Here).then(|| "2026-01-31 14:05".into()),
        ..Followup::default()
    };
    let session =
        |state| Session { state, agent: Some(Agent::Claude), ..crate::kept::tests::session("a", 0, State::Ready) };
    let says = |way, state| waits(&away(way), &session(state), "2026-01-30");
    let (off, on) = (State::Elsewhere, State::Working);
    assert_eq!(says(Way::Here, off), "Waits until Ben is online, but not longer than 31 Jan, 14:05");
    assert_eq!(
        [says(Way::Here, on), says(Way::Leaving, on), says(Way::There, on)],
        ["On its way to Ben", "On its way to Ben", "Waits until Claude is done"]
    );
    let foreign = Session { foreign: true, ..session(on) };
    assert_eq!(
        [Way::Leaving, Way::There].map(|way| waits(&away(way), &foreign, "")),
        ["On its way to Ben", "Waits until Claude is done. Ben has an older AgentMind, so it cannot go in earlier"]
    );
    assert!(
        says(Way::Leaving, off).starts_with("May have reached Ben")
            && says(Way::There, off).starts_with("Ben has it. ")
    );
    assert_eq!(says(Way::There, State::Closed), "Waits until the session is open again");
    let hidden = Followup { hidden: true, ..away(Way::Leaving) };
    assert_eq!(waits(&hidden, &session(on), ""), "On its way to Ben. The secret in it is left out for Claude");
    // The engine refuses to remove the last two.
    assert_eq!(
        [Way::Here, Way::Leaving, Way::There].map(|way| fixed(&away(way)).map(|(_, remove)| remove)),
        [None, Some(false), Some(false)]
    );
    let secret = Followup { editable: false, ..away(Way::Here) };
    assert!(fixed(&secret).is_some_and(|(why, remove)| why.contains("secret") && remove));

    let line = |state, queue: &[Followup]| held_back(&session(state), queue, "2026-01-31");
    let (one, whole) = line(State::Elsewhere, &[away(Way::There), away(Way::Here)]).unwrap();
    assert_eq!(one, "Waits until it is online");
    assert!(whole.starts_with("Waits for Ben to come online, until 14:05. "));
    assert!(
        line(State::Elsewhere, &[away(Way::Here), away(Way::Here)])
            .unwrap()
            .1
            .starts_with("2 wait for Ben to come online, the first until 14:05. ")
    );
    assert_eq!([line(State::Ready, &[away(Way::Here)]), line(State::Elsewhere, &[away(Way::There)])], [None, None]);
    let (_, closed) = line(State::Closed, &[away(Way::There), away(Way::There)]).unwrap();
    assert!(closed.starts_with("2 follow-ups wait until the session is open again. "));
    let failed = Followup { failed: Some("no".into()), ..away(Way::Here) };
    assert_eq!(held(&session(State::Elsewhere), &[failed], ""), None, "its row says it");
}

fn waiting() -> Followup {
    Followup { id: 1, text: "hi".into(), editable: true, ..Followup::default() }
}

#[test]
fn a_folder_of_another_device_is_trusted_there() {
    let why = format!("Studio: {}", Blocked::FolderNotTrusted);
    assert_eq!(
        trust_there(&why, "Studio", "send this again").as_deref(),
        Some(
            "Claude Code does not trust this folder on Studio yet. Trust it in AgentMind there, then send this again."
        )
    );
    assert_eq!(trust_there(&Blocked::FolderGone.to_string(), "Studio", "send this again"), None);
}

#[test]
fn a_reason_is_a_few_words_long() {
    let short = |why: Blocked| brief(&why.to_string());
    assert_eq!(
        [short(Blocked::UpdateClaude), short(Blocked::FolderGone)],
        ["Update Claude Code first", "Its folder is gone"]
    );
    assert_eq!([brief("Ben is offline."), brief(REFUSED)], ["Ben is offline", "Only possible at that device"]);
}

#[test]
fn a_removed_worktree_comes_back_while_its_branch_is_there() {
    let session = |removed| Session {
        blocked: Some(Blocked::FolderGone.to_string()),
        removed: Some(removed),
        ..crate::kept::tests::session("a", 0, State::Closed)
    };
    assert_eq!(notice(&session(Removed::Branch)).and_then(|notice| notice.step), Some(Step::Restore));
    let gone = session(Removed::Nothing);
    assert_eq!(notice(&gone), None);
    assert_eq!(brief(&sending(&gone).unwrap_err()), "Its worktree was removed, and its branch is gone too");
}

#[test]
fn without_the_add_on_a_follow_up_waits_and_the_box_has_the_button() {
    let session = |why: &str| Session {
        agent: Some(Agent::Claude),
        blocked: Some(why.into()),
        ..crate::kept::tests::session("a", 0, State::Working)
    };
    let step = |session: &Session| notice(session).and_then(|notice| notice.step);
    let missing = session(ADD_ON_MISSING);
    assert_eq!(
        [step(&missing), step(&session(ADD_ON_OFF)), step(&session(ADD_ON_STARTING))],
        [Some(Step::AddOn(AddOn::Add)), Some(Step::AddOn(AddOn::SwitchOn)), None]
    );
    assert_eq!(held(&missing, &[waiting()], ""), None, "the line with the button says it");
    assert!(
        sending(&missing)
            .unwrap()
            .unwrap()
            .ends_with("Your follow-up waits until the add-on is there or the session is closed.")
    );
    // Only its own computer can add it, and a finished session needs none.
    for (other, says) in [
        (Session { computer: Some("Ben".into()), ..missing.clone() }, "on Ben"),
        (Session { state: State::Closed, ..missing.clone() }, ""),
    ] {
        assert!(sending(&other).unwrap_err().contains(says) && step(&other).is_none());
    }
    assert!(
        sending(&Session { goes_on: true, state: State::Closed, ..missing })
            .unwrap()
            .unwrap()
            .contains("starts it again")
    );
    assert_eq!(sending(&session("Update it.")), Err("Update it.".into()));
    // One that starts by itself is no business of the person, until something waits for it. Then it also goes in when a
    // session is closed, on a teammate's computer too.
    let starting = session(ADD_ON_STARTING);
    for session in [Session { computer: Some("Ben".into()), ..starting.clone() }, starting] {
        assert!(
            sending(&session).unwrap().unwrap().ends_with("or the session is closed.") && notice(&session).is_none()
        );
        assert_eq!(held(&session, &[waiting()], "").unwrap().short, "Waits for the add-on");
    }
}

#[test]
fn what_only_another_program_can_do_offers_to_go_on_here() {
    let open = Session { agent: Some(Agent::Claude), moves: true, ..crate::kept::tests::session("a", 0, State::Ready) };
    let says = |session: &Session| notice(session).map(|notice| (notice.short, notice.step));
    let come = Some(Step::Come);
    assert_eq!(says(&open), None, "nothing is missing there");
    let asks = Session { state: State::NeedsYou, needs_you: Some("Asks".into()), ..open.clone() };
    assert_eq!(says(&asks), Some(("Answer it in Claude Code".into(), come)));
    let still_there = Session { still: Some(String::new()), ..open.clone() };
    assert_eq!(says(&still_there), Some((still(&still_there).unwrap(), come)));
    let blocked = Session { blocked: Some(ADD_ON_STARTING.into()), ..open.clone() };
    assert_eq!(held(&blocked, &[waiting()], "").unwrap().step, come);

    let waits_here = Session { coming: Some(Coming::Waits), computer: Some("Ben".into()), ..asks };
    assert_eq!(says(&waits_here), Some(("Close it in Claude on Ben to go on here".into(), Some(Step::Stay))));
    assert_eq!(held(&waits_here, &[waiting()], ""), None, "it is said once");
    assert_eq!(waits(&waiting(), &waits_here, ""), "Waits until you close it in Claude on Ben");
    let why = |for_whom: &str| format!("{for_whom}{}", Blocked::OpenElsewhere);
    let says = |why: &str, session: &Session| elsewhere(why, session);
    let mac = if cfg!(target_os = "macos") { "this Mac" } else { "this device" };
    let in_app = Session { in_app: true, ..open.clone() };
    let own = format!("This is for Ana Lee. Open in Claude's app on {mac}");
    assert_eq!(says(&why("This is for Ana Lee. "), &in_app), Some(own));
    assert_eq!(says(&why(""), &open).unwrap(), format!("Open in Claude Code on {mac}"));
    let there = Session { computer: Some("Ben".into()), ..open.clone() };
    assert_eq!(says(&why("Ben: "), &there).unwrap(), "Open in Claude Code on Ben");
    assert_eq!(says("No.", &open), None);
    let ours = Session { ours: true, ..open.clone() };
    let closed = Session { state: State::Closed, ..open.clone() };
    assert_eq!([&open, &there, &ours, &closed, &blocked].map(goes_there), [true, true, false, false, false]);
    let failed = Session { coming: Some(Coming::Failed("No.".into())), ..open };
    let notice = notice(&failed).unwrap();
    assert_eq!((notice.whole.as_str(), notice.step), ("It could not go on here. No.", Some(Step::Stay)));
}

#[test]
fn the_box_says_only_what_changes_what_happens_to_a_message() {
    let session = |state| Session {
        state,
        agent: Some(Agent::Claude),
        folder: Some("/work/shop".into()),
        ..crate::kept::tests::session("a", 0, State::Ready)
    };
    let waiting = waiting();
    let short = |session: &Session| notice(session).map(|notice| notice.short);
    for state in [State::Ready, State::Limit, State::Closed, State::Working, State::Looking, State::Unknown] {
        assert_eq!(short(&session(state)), None, "the page says it above");
    }
    assert_eq!(
        [State::Ready, State::Starting, State::Stopping, State::Failed].map(|now| state(&session(now)).to_string()),
        ["Ready", "Starting", "Stopping", BROKE]
    );

    let on = Session { goes_on: true, rights: Some(Rights::Read), ..session(State::Closed) };
    assert_eq!((short(&on), on.rights.and_then(may)), (None, Some(("read-only", "Read only"))));
    assert_eq!(
        sending(&on).unwrap().unwrap(),
        "Your follow-up starts it again in shop. It can only read files, and what needs more is refused."
    );
    assert_eq!(waits(&waiting, &on, ""), "Waits until Claude takes it");
    let cursor = Session { agent: Some(Agent::Cursor), ..session(State::Working) };
    assert_eq!(
        waits(&waiting, &cursor, ""),
        "Cursor takes nothing into a running turn, so it waits until Cursor is done"
    );
    let joins = Session { joins: true, ..session(State::Working) };
    assert_eq!(sending(&joins).unwrap().unwrap(), "Claude works. Your follow-up waits until it is done.");
    assert_eq!(joins_now(&joins).unwrap(), "Claude reads your follow-up after this step.");
    assert_eq!(joins_now(&cursor), None);
    let row = |session: &Session| held(session, std::slice::from_ref(&waiting), "").map(|held| held.short);
    assert_eq!(row(&joins).unwrap(), "Waits until Claude is done");
    let leads = Session { agents_working: 2, ..joins };
    assert_eq!(row(&leads).unwrap(), "Waits until Claude and its 2 agents are done");
    assert!(held(&cursor, std::slice::from_ref(&waiting), "").unwrap().whole.starts_with("Cursor takes nothing"));
    let app = Session { needs_app: true, ..on.clone() };
    assert_eq!(notice(&app).map(|n| (n.short, n.step)), Some(("Needs VS Code".into(), Some(Step::OpenCode))));
    let copilot = Session { agent: Some(Agent::Copilot), ..session(State::Closed) };
    assert!(sending(&copilot).unwrap_err().contains("copilot command is not on this device"));
    assert!(
        sending(&Session { computer: Some("Ben".into()), ..copilot })
            .unwrap_err()
            .contains("only while the session is open in VS Code")
    );
    let cline = |state, computer| Session { agent: Some(Agent::Cline), computer, ..session(state) };
    assert_eq!(
        sending(&cline(State::Working, None)).unwrap_err(),
        "Go on with this session in Cline, or continue in another agent."
    );
    assert_eq!(
        sending(&cline(State::Closed, Some("Ben".into()))).unwrap_err(),
        "Go on with this session in Cline on Ben, or continue in another agent."
    );
    assert_eq!(sending(&session(State::Closed)).unwrap_err(), "Open it in Claude Code to send a follow-up.");

    let commits = ["1a2b3c4d5e", "9f8e7d6c5b"].map(|hash| Commit {
        hash: hash.into(),
        message: "Add the coupon".into(),
        at: String::new(),
    });
    assert_eq!(
        ["9f8e7d6 Add the coupon", "0000000 Gone", ""].map(|name| commit_of(&commits, name)),
        [Some(1), None, None]
    );

    let asked = Session { needs_you: Some("It needs your permission to continue.".into()), ..session(State::NeedsYou) };
    assert_eq!((state(&asked), short(&asked)), ("Needs your permission", Some("Answer it in Claude Code".into())));
    let ours = Session { ours: true, stops: true, ..asked.clone() };
    assert_eq!(notice(&ours).unwrap().step, Some(Step::Stop));
    assert!(!sending(&ours).unwrap().unwrap().contains("Answer it in"));
    let codex = Session { agent: Some(Agent::Codex), ..ours };
    assert!(!about_blocked(&codex, false).contains("/approve"));
    assert!(about_blocked(&Session { ours: false, ..codex }, false).contains("/approve"));
    let hidden = Session { attach: Some("claude attach 1a2b3c4d".into()), ..asked.clone() };
    assert_eq!(notice(&hidden).map(|n| (n.short, n.step)), Some(("Waits for you".into(), Some(Step::Attach))));
    let away = Session { computer: Some("Ben".into()), ..asked };
    assert_eq!(sending(&away).unwrap().unwrap(), "Needs your permission. Answer it in Claude Code on Ben.");
    assert_eq!(short(&away).unwrap(), "Answer it in Claude Code on Ben");

    let paused = |agent, paused| Session { agent: Some(agent), paused: Some(paused), ..session(State::Ready) };
    let says =
        |session: &Session, waiting: &[Followup]| held(session, waiting, "2026-01-31").map(|n| (n.short, n.step));
    let (claude, codex) = (
        Session { waits_there: true, ..paused(Agent::Claude, Paused::Stopped) },
        Session { goes_on: true, state: State::Closed, ..paused(Agent::Codex, Paused::Stopped) },
    );
    let one = std::slice::from_ref(&waiting);
    assert_eq!(
        says(&Session { waits_there: true, ..paused(Agent::Codex, Paused::Stopped) }, one),
        Some(("Write in the session once".into(), Some(Step::OpenIn)))
    );
    assert_eq!(says(&Session { goes_on: false, ..codex.clone() }, one).unwrap().0, "Waits until it is open");
    assert_eq!(
        held(&claude, one, "").unwrap().whole,
        "You stopped Claude Code. Write in the session once, then this is sent."
    );
    assert_eq!(says(&codex, one), Some(("You stopped Codex".into(), Some(Step::Continue))));
    assert_eq!((says(&codex, &[]), short(&codex)), (None, None), "nothing waits");
    let error = Session { state: State::Failed, ..paused(Agent::Claude, Paused::Error) };
    assert_eq!(
        [
            state(&error),
            state(&Session { state: State::Working, ..error.clone() }),
            state(&Session { state: State::Ready, agents_working: 1, ..error.clone() })
        ],
        [BROKE, "Working", "Working"]
    );
    assert_eq!([&Session { closed: true, ..error.clone() }, &codex].map(state), [BROKE, "Finished"]);
    let credit = paused(Agent::Codex, Paused::Credit { until: Some("2026-01-31 14:05".into()) });
    assert_eq!(says(&credit, one), Some(("Out of credit until 14:05".into(), Some(Step::Continue))));
    assert_eq!(out_of_credit(&credit, "2026-01-30").unwrap(), "Out of credit until 31 Jan, 14:05");
    assert_eq!(
        out_of_credit(&Session { resumes: true, ..credit.clone() }, "2026-01-31").unwrap(),
        "Continues at 14:05"
    );
    let other = Login { name: "Work".into(), ..Login::default() };
    let sooner = |full| free_sooner(&credit, &other, full, "2026-01-31");
    assert_eq!(sooner("2026-01-31 12:30").unwrap(), "Work has credit again at 12:30");
    assert_eq!(sooner("2026-01-31 15:00"), None);
    assert_eq!(out_of_credit(&codex, ""), None, "it was stopped");
    let there = Session { computer: Some("Ben".into()), ..codex };
    assert_eq!(says(&there, one), Some(("Codex was stopped there".into(), None)));
}

#[test]
fn a_stop_that_changed_nothing_says_what_else_can_be_done() {
    let session = |still: &str| Session {
        agent: Some(Agent::Copilot),
        in_vscode: true,
        still: Some(still.into()),
        ..crate::kept::tests::session("a", 0, State::Working)
    };
    assert_eq!(still(&session("")).unwrap(), "It is still working. Stop it in VS Code.");
    assert_eq!(still(&session("It is still working. Stop it there.")).unwrap(), "It is still working. Stop it there.");
    assert_eq!(still(&session("Press Esc there.")).unwrap(), "It is still working. Press Esc there.");
    assert_eq!(
        still(&session("VS Code did not answer.")).unwrap(),
        "It is still working. VS Code did not answer. Stop it in VS Code."
    );
    let away = Session { computer: Some("Studio".into()), agent: Some(Agent::Claude), in_vscode: false, ..session("") };
    assert_eq!(stop_there(&away), "Stop it in Claude Code on Studio");
}

#[test]
fn an_offline_session_takes_follow_ups_unless_the_reason_is_known() {
    let offline = Session { computer: Some("Ben".into()), ..crate::kept::tests::session("a", 0, State::Elsewhere) };
    assert!(sending(&offline).unwrap().unwrap().starts_with("Ben is offline."));
    assert_eq!((notice(&offline), state(&offline)), (None, "Offline"));
    let closed = Session { blocked: Some("It was finished.".into()), ..offline.clone() };
    assert_eq!((sending(&closed), state(&closed)), (Err("It was finished.".into()), "Finished"));
    let failed = |why: &str| Session { failed: Some(why.into()), ..offline.clone() };
    assert_eq!(
        [asks(&failed("no")), asks(&failed("It may have arrived."))],
        [Some("Follow-up not delivered"), Some("Follow-up may not have arrived")]
    );
}

#[test]
fn a_card_says_what_an_agent_wants_and_the_badge_stays_short() {
    let session = Session {
        needs_you: Some("Wants to run cargo test".into()),
        ..crate::kept::tests::session("a", 0, State::NeedsYou)
    };
    assert_eq!((asks(&session), state(&session)), (Some("Wants to run cargo test"), "Needs your permission"));
}

#[test]
fn a_card_says_what_is_asked_before_the_last_message_and_nothing_when_there_is_neither() {
    let mut session = crate::kept::tests::session("a", 0, State::Ready);
    session.latest.line = " \n".into();
    assert_eq!(gist(&session), None);
    session.latest.line = "Done. ".into();
    assert_eq!(gist(&session), Some(("Done.", false)));
    session.needs_you = Some("It asked you a question.".into());
    assert_eq!(gist(&session), Some(("Asks a question", true)));
}

#[test]
fn times_and_projects_read_naturally() {
    let now = 1_000_000_000;
    assert_eq!(
        ["Now", "59 min", "23 h", "3 d", "2 mo"],
        [59, 3599, 86_399, 260_000, 5_300_000].map(|s| ago(now - s, now))
    );
    assert_eq!(clock("2026-01-31 14:05", "2026-01-31"), "14:05");
    assert_eq!(clock("2026-01-31 14:05", "2026-02-01"), "31 Jan, 14:05");
    assert_eq!(
        ["2026-12-25 13:23", "2024-02-29 09:00", ""].map(moment),
        ["Friday, 25 December 2026 at 13:23", "Thursday, 29 February 2024 at 09:00", ""]
    );
    assert_eq!([0, 999, 1_204, 25_638, 1_000_000].map(number), ["0", "999", "1,204", "25,638", "1,000,000"]);
    assert_eq!([count(1, "file"), count(1_204, "file")], ["1 file", "1,204 files"]);
    let worked = |seconds, files, commits, steps| worked(seconds, files, commits, steps).unwrap_or_default();
    assert_eq!(
        [worked(Some(40), 0, 0, false), worked(None, 0, 0, false), worked(None, 0, 0, true)],
        ["", "", "Worked"]
    );
    assert_eq!(
        [worked(Some(40), 0, 0, true), worked(Some(250), 3, 1, true)],
        ["Worked for 40 s", "Worked for 4 min · 3 files · 1 commit"]
    );
    assert_eq!(
        [worked(Some(7230), 0, 0, false), worked(Some(3700), 0, 0, false)],
        ["Worked for 2 h", "Worked for 1 h 1 min"]
    );
    assert_eq!([worked(None, 2, 1, true), worked(Some(0), 1, 0, false)], ["2 files · 1 commit", "1 file"]);
    assert_eq!(
        [None, Some(900), Some(22_400), Some(80_000), Some(3_900_000)].map(took),
        ["", "", "22 s", "1 min 20 s", "1 h 5 min"]
    );
    let looked = |files, searches| {
        let Many { verb, what, rest } = looked(files, searches, false);
        format!("{verb} {what} {rest}")
    };
    assert_eq!(
        [looked(6, 2), looked(1, 0), looked(0, 7)],
        ["Read 6 files and searched twice", "Read 1 file ", "Searched 7 times "]
    );
    assert_eq!(
        [thinking(true, None), thinking(true, Some(9)), thinking(false, None)],
        ["Thinking", "Thinking", "Thought"]
    );
    assert_eq!(
        [0, 2_810, 65_000].map(|ms| thinking(false, Some(ms))),
        ["Thought for 1 s", "Thought for 3 s", "Thought for 1 min"]
    );
    let end = |at: &str, seconds| ended(&Ended { at: at.into(), seconds }, "2026-01-31");
    assert_eq!(
        [end("2026-01-31 14:05", Some(250)), end("2026-01-30 14:05", None), end("", Some(6))],
        ["14:05 · 4 min", "30 Jan, 14:05", "6 s"]
    );
    assert_eq!(["shop", "me/shop", "me/shop"], ["local/shop", "github.com/me/shop", "me/shop"].map(project));
}

#[test]
fn an_agent_says_how_long_it_took_or_when_it_was_last_heard() {
    let agent = |state| SubAgent {
        id: "a".into(),
        task: "Look".into(),
        role: String::new(),
        state,
        started: 1000,
        at: 1300,
        started_on: String::new(),
        last_on: "2026-01-02 14:05".into(),
        parent: None,
        files: 0,
        commits: 0,
        doing: None,
    };
    let time = |state| agent_time(&agent(state), "2026-01-02", 1600);
    assert_eq!(
        [SubAgentState::Working, SubAgentState::Finished, SubAgentState::Unknown].map(time),
        ["10 min", "5 min", "14:05"]
    );
}

#[test]
fn only_an_agent_with_sessions_is_said_to_write_no_tokens() {
    let says = |agents: &[Agent]| {
        let session = |agent: &Agent| Arc::new(Session { agent: Some(*agent), ..Session::default() });
        no_tokens(&agents.iter().map(session).collect::<Vec<_>>())
    };
    assert_eq!(says(&[Agent::Claude]), None);
    assert_eq!(says(&[Agent::Cursor]).unwrap(), "Cursor writes down no tokens, so it is missing here.");
    let two = says(&[Agent::Cursor, Agent::Claude, Agent::Kiro, Agent::Cursor]).unwrap();
    assert_eq!(two, "Kiro and Cursor write down no tokens, so they are missing here.");
    assert!(
        says(&[Agent::Cursor, Agent::Kiro, Agent::Antigravity]).unwrap().starts_with("Antigravity, Kiro and Cursor")
    );
}

#[test]
fn another_account_is_named_and_the_person_hears_what_it_gets() {
    let who = Who { name: "Ana Lee".into(), email: "ana@shop.test".into(), ..Who::default() };
    let work = Login { name: "ana@shop.test".into(), who, whose: Whose::Said, ..Login::default() };
    assert_eq!(
        [with_account("Codex", Some(&work)), with_account("Codex", None)],
        ["Codex · Ana Lee (ana@shop.test)", "Codex"]
    );
    assert_eq!(whose(&work), "Ana Lee (ana@shop.test)");
    assert_eq!(whose(&Login { whose: Whose::Nobody, ..work }), "Not signed in · Ana Lee (ana@shop.test)");
    let of = |state| whose(&Login { name: "Looking".into(), whose: state, ..Login::default() });
    assert_eq!(
        [Whose::NotAsked, Whose::Nobody, Whose::Unsaid].map(of),
        ["Looking", "Not signed in, see Settings", "Does not say who is signed in"]
    );
    let whole = "Work gets the whole conversation, and its organization may be able to read it.";
    assert_eq!(other_account("Work", true), whole);
    assert!(other_account("Work", false).starts_with("Work gets a summary"));
    for agent in Agent::ALL {
        assert_eq!(one_account(agent).is_none(), crate::app::App::takes_accounts(agent), "{agent:?}");
    }
}

#[test]
fn a_session_says_whose_account_it_has_or_why_nobody_can_tell() {
    let who = Who { name: "Ana Lee".into(), ..Who::default() };
    let ana = Login { name: "Ana Lee".into(), who, whose: Whose::Said, ..Login::default() };
    let of = |whose| Login { whose, ..Login::default() };
    let session = |agent| Session { agent: Some(agent), ..Session::default() };
    let (claude, kiro) = (session(Agent::Claude), session(Agent::Kiro));
    let there = Session { computer: Some("Studio".into()), ..claude.clone() };
    let own = Session { account: Some(ana.clone()), ..claude.clone() };
    assert_eq!(account(&own, None, true), ("Ana Lee".into(), None));
    assert_eq!(account(&claude, Some(&ana), false).0, "Ana Lee");
    assert_eq!(account(&claude, Some(&ana), true).0, "Account removed from AgentMind", "not the usual one");
    assert_eq!(account(&there, Some(&ana), false).0, "Ana Lee", "the only one there");
    for (usual, several) in [(None, false), (Some(&ana), true)] {
        assert_eq!(account(&there, usual, several).0, "Account known only on Studio");
    }
    let unknown = of(Whose::NotAsked);
    assert_eq!(account(&claude, Some(&unknown), false).1.as_deref(), Some("See Providers in Settings."));
    assert!(account(&there, Some(&unknown), false).1.unwrap().contains("on that device"));
    let editor = Session { agent: Some(Agent::Copilot), in_vscode: true, ..own };
    assert_eq!(account(&editor, Some(&ana), true), (IN_VSCODE.into(), None));
    let terminal = Session { in_vscode: false, ..editor.clone() };
    assert_eq!(account(&terminal, Some(&ana), true).0, "Ana Lee");
    assert_eq!(place(&editor), "VS Code");
    assert_eq!(place(&terminal), "GitHub Copilot");
    assert_eq!(account(&kiro, Some(&of(Whose::Unsaid)), false), (UNSAID.into(), one_account(Agent::Kiro)));
}

#[test]
fn the_box_says_when_another_one_can_go_on_and_who_gets_what_waits() {
    let session = |agent, state| Session { agent: Some(agent), state, ..Session::default() };
    let says = |session: &Session, next: &str, account: Option<(&str, bool)>, waiting| {
        before_next(session, next, account, false, waiting)
            .map(|notice| (notice.short, notice.step))
            .unwrap_or_default()
    };
    let (claude, copilot) = (session(Agent::Claude, State::Ready), session(Agent::Copilot, State::Ready));
    assert_eq!(says(&claude, "Codex", None, 0), (String::new(), None));
    assert_eq!(says(&claude, "Codex", None, 2).0, "2 follow-ups stay with Claude");
    assert_eq!(says(&claude, "Work", Some(("Work", true)), 0).0, "Work gets the whole conversation");
    assert_eq!(says(&claude, "Work", Some(("Work", true)), 1).0, "Work gets the whole conversation");
    assert_eq!(
        says(&copilot, "Work", Some(("Work", false)), 1).0,
        "Work gets a summary. 1 follow-up stays with Copilot"
    );
    let lacks = before_next(&claude, "Work", Some(("Work", true)), true, 0).unwrap();
    assert!(
        lacks.short.ends_with(", without your instructions") && lacks.whole.ends_with(&no_instructions(Agent::Claude))
    );
    let works = Session { stops: true, ..session(Agent::Claude, State::Working) };
    assert_eq!(says(&works, "Codex", None, 1), ("Codex can start when Claude is done".into(), Some(Step::Stop)));
    let helpers = Session { agents_working: 1, ..claude };
    assert_eq!(says(&helpers, "Codex", None, 0), ("Codex can start when Claude is done".into(), None));
}

#[test]
fn a_session_that_rests_says_what_goes_on_behind_it() {
    let session = |state, behind: &[&str]| Session {
        state,
        behind: behind.iter().map(|what| what.to_string()).collect(),
        ..Session::default()
    };
    assert_eq!(behind(&session(State::Ready, &[])), None);
    assert_eq!(behind(&session(State::Ready, &["Run all tests"])).unwrap(), "In the background: Run all tests");
    assert_eq!(behind(&session(State::Ready, &["a", "b"])).unwrap(), "2 commands in the background");
    assert_eq!(behind(&session(State::Working, &["a"])), None, "it says what it does itself");
    let leads = |state, behind: &[&str]| Session { agents_working: 5, ..session(state, behind) };
    assert_eq!(meanwhile(&leads(State::Ready, &[])).unwrap(), "5 agents working");
    assert_eq!(meanwhile(&leads(State::Ready, &["a"])).unwrap(), "5 agents working · In the background: a");
    assert_eq!(meanwhile(&leads(State::Working, &[])), None);
}

#[test]
fn a_deletion_names_the_device_of_the_session() {
    let here = Session { agent: Some(Agent::Claude), ..crate::kept::tests::session("a", 0, State::Ready) };
    let there = Session { computer: Some("Ben's PC".into()), ..here.clone() };
    let says = |session: &Session, team| deleting(session, team, 0);
    assert_eq!(says(&here, false), "It goes from AgentMind. Claude Code keeps its own copy.");
    assert!(says(&here, true).starts_with("It goes from AgentMind, here and on all connected devices."));
    assert!(says(&there, true).starts_with("It is on Ben's PC, and goes from AgentMind there and on all"));
    let all = deleting_all("acme/shop", 1, 0, &["Ben's PC"], true, 0);
    assert!(all.starts_with("Every session listed under acme/shop, also those on Ben's PC. They go"), "{all}");
    assert!(all.ends_with(" 1 stays, because it works."), "{all}");
}

#[test]
fn a_message_sent_now_has_the_local_time_that_its_record_will_have() {
    // 2026-01-31 14:05:59 UTC.
    let at = 1_769_868_359;
    assert_eq!(local(at, 0, "2026-01-31"), "2026-01-31 14:05");
    assert_eq!(local(at, -5 * 3600, "2026-01-31"), "2026-01-31 09:05");
    assert_eq!(local(at, 10 * 3600 + 1800, "2026-02-01"), "2026-02-01 00:35");
    assert_eq!(local(at, 0, ""), "", "unknown before the day is read");
}

#[test]
fn the_first_import_says_how_far_it_is() {
    assert_eq!(importing((55, 84)), "Importing your sessions: 55 of 84 files");
}

#[test]
fn one_line_says_how_many_went_because_their_folder_is_gone() {
    assert_eq!(gone_put_away(1), "1 session whose folder is gone is in the archive now");
    assert_eq!(gone_put_away(126), "126 sessions whose folder is gone are in the archive now");
}

/// A Codex without `queue` keeps the message, says what helps and offers to go on here (issue 143).
#[test]
fn a_codex_too_old_for_an_open_session_keeps_the_message() {
    let why = format!("Codex 0.146.1 {}", crate::app::OLD_CODEX);
    let old = Session {
        agent: Some(Agent::Codex),
        moves: true,
        blocked: Some(why.clone()),
        ..crate::kept::tests::session("a", 0, State::Ready)
    };
    let says = sending(&old).unwrap().unwrap();
    assert!(says.starts_with(&why) && says.ends_with("waits until Codex is updated or the session is closed there."));
    assert_eq!(
        notice(&old).map(|notice| (notice.short, notice.step)),
        Some(("Update Codex, or close it there".into(), Some(Step::Come)))
    );
    assert_eq!(waits(&waiting(), &old, ""), "Waits until Codex is updated or the session is closed there");
    assert!(!goes_at_once(&old));
}
