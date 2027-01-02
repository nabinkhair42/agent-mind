use super::*;
use crate::delivery::deliver_to;
use crate::exchange::tests::{carry, device, hears};
use crate::{
    Agent, Homes, KEPT, LiveSession, approvals, claude_done, claude_next, free, queued, reply, runs, tell, tell_with,
    tend,
};
use agentmind::store::put_edge;
use agentmind::turns::{self, Why};
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agentmind-lead-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// All sessions but `x` are in one project.
fn in_shop(store: &mut Store, sessions: &[&str]) {
    let tx = store.conn.transaction().unwrap();
    for id in sessions {
        put_edge(&tx, &format!("session:{id}"), "in", "project:host/shop", "2026-01-01T00:00:00Z").unwrap();
    }
    tx.commit().unwrap();
}

/// The program of the session `a` itself, see `runs::begins`.
fn room() -> Caller<'static> {
    Caller { key: Some("k"), ..Caller::plain(Some("a"), "shop") }
}

fn led(store: &Store, homes: &Homes, to: &str, text: &str) -> Res<(i64, String)> {
    tell_with(store, homes, &room(), to, text, false, &Choice::default())
}

fn mode(id: &str) -> Choice {
    Choice { mode: Some(id.into()), ..Choice::default() }
}

/// What a free session of Codex gets, with the mode.
fn codex_gets(store: &Store) -> Option<(String, Option<String>)> {
    let live = LiveSession { busy: Some(false), ..LiveSession::free(Agent::Codex, "c", "") };
    let got = std::cell::RefCell::new(None);
    let send = |_: &LiveSession, one: &Claimed| {
        may_choose(store, "c", one)?;
        if known_free(store, "c")? && !one.pushed {
            return Err(KEPT.into());
        }
        *got.borrow_mut() = Some((one.id, one.text.clone(), one.choice.mode.clone()));
        Ok(())
    };
    deliver_to(store, &[live], send).unwrap();
    let (id, text, mode) = got.into_inner()?;
    crate::set_status(store, "c", id, "sent").unwrap();
    Some((text, mode))
}

#[test]
fn a_control_room_gives_work_in_every_mode_until_the_person_takes_the_role_back() {
    let dir = folder("work");
    let mut store = device(&dir.join("graph.db"), &["a", "b", "c", "x"], "pc", &[]);
    in_shop(&mut store, &["a", "b", "c"]);
    let homes = Homes { data: dir.clone(), ..Homes::default() };
    let give = |to: &str, choice: &Choice| tell_with(&store, &homes, &room(), to, "Build it", false, choice);
    free::note(&dir, "b", true).unwrap();
    // Without the role everything is as before, and an agent hears how its person can give it.
    let refused = give("b", &Choice::default()).unwrap_err().to_string();
    assert!(refused.contains(KEPT) && refused.contains("in its menu"), "{refused}");
    assert_eq!(give("c", &mode("Workspace")).unwrap_err().to_string(), NO_ROLE);
    for act in [Act::Stop, Act::Mode("Plan".into())] {
        assert_eq!(direct(&store, &room(), "c", &act, Duration::ZERO).unwrap_err().to_string(), NO_ROLE);
    }

    store.make_lead("a", false, false).unwrap();
    // Another program that says the id of the control room gets nowhere, and the person is asked.
    runs::begins(&dir, "a", "k").unwrap();
    for (to, choice) in [("b", Choice::default()), ("c", mode("plan"))] {
        for key in [None, Some("other")] {
            let false_one = Caller { key, ..room() };
            let refused = tell_with(&store, &homes, &false_one, to, "Harm", false, &choice).unwrap_err().to_string();
            assert!(refused.contains("nothing was sent"), "{refused}");
            assert!(direct(&store, &false_one, to, &Act::Stop, Duration::ZERO).is_err());
        }
        assert!(queued(&store, to).unwrap().is_empty());
    }
    assert_eq!(approvals(&store).unwrap().len(), 4, "once for each program and session that it wants to lead");
    // As any agent it still tells, without the role.
    tell(&store, &homes, Some("a"), "shop", "c", "News", false).unwrap();
    assert!(!codex_gets(&store).unwrap().0.contains("control room"));
    // Without checks: into the turn that runs, and it still says that no person typed it.
    give("b", &Choice::default()).unwrap();
    let work = hears(&store, "b").unwrap();
    assert!(work.contains("no person typed it") && work.contains("Work a (session:a)"), "{work}");
    // In another mode for this work, which its conversation shows.
    give("c", &mode("Approve for me")).unwrap();
    assert_eq!(codex_gets(&store).unwrap().1.as_deref(), Some("approve-for-me"));
    let noted: String =
        store.conn.query_row("SELECT words FROM mode_by WHERE owner = 'session:c'", [], |r| r.get(0)).unwrap();
    assert_eq!(noted, "Approve for me, by Work a");
    // As it is.
    give("c", &Choice::default()).unwrap();
    assert_eq!(codex_gets(&store).unwrap().1, None);
    // A mode without checks only when the person allowed that too. The work arrives, and the control room hears why.
    give("c", &mode("full-access")).unwrap();
    assert_eq!(codex_gets(&store), None);
    let (work, now) = codex_gets(&store).unwrap();
    assert!(work.contains("Build it") && now.is_none());
    let why = hears(&store, "a").unwrap();
    assert!(why.contains("Work c (session:c)") && why.contains(NOT_FREED), "{why}");
    store.make_lead("a", false, true).unwrap();
    give("c", &mode("Full access")).unwrap();
    assert_eq!(codex_gets(&store).unwrap().1.as_deref(), Some("full-access"));
    // Claude Code keeps its mode where the person has it open.
    free::note(&dir, "b", false).unwrap();
    give("b", &mode("auto")).unwrap();
    let next = claude_next(&store, "b", false).unwrap().unwrap();
    assert!(next.contains("Build it") && next.contains(r#""mode":null"#), "{next}");
    let id = serde_json::from_str::<serde_json::Value>(&next).unwrap()["id"].as_i64().unwrap();
    claude_done(&store, id, "sent", "").unwrap();
    assert!(hears(&store, "a").unwrap().contains("Shift+Tab"));

    // Not in another project, and nobody else has the role.
    assert_eq!(give("x", &mode("plan")).unwrap_err().to_string(), NO_ROLE);
    let other = tell_with(&store, &homes, &Caller::plain(Some("c"), "shop"), "b", "x", false, &mode("plan"));
    assert_eq!(other.unwrap_err().to_string(), NO_ROLE);

    // The person takes it back while work waits.
    free::note(&dir, "b", true).unwrap();
    give("b", &Choice::default()).unwrap();
    give("c", &mode("read-only")).unwrap();
    store.end_lead("a").unwrap();
    assert_eq!(claude_next(&store, "b", true).unwrap(), None);
    assert!(queued(&store, "b").unwrap().iter().all(|one| !one.text.contains("read-only")), "refused, and not shown");
    assert_eq!((codex_gets(&store), codex_gets(&store).unwrap().1), (None, None), "it goes as that of any agent");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_control_room_without_checks_hears_answers_and_its_own_stop_holds_nothing_back() {
    let dir = folder("answers");
    let path = dir.join("graph.db");
    let mut store = device(&path, &["a", "b", "c"], "pc", &[]);
    in_shop(&mut store, &["a", "b", "c"]);
    let homes = Homes { data: dir.clone(), ..Homes::default() };
    free::note(&dir, "a", true).unwrap();
    let answer = |store: &Store| {
        let (number, _) = tell(store, &homes, Some("a"), "shop", "b", "Push it", true).unwrap();
        hears(store, "b").unwrap();
        reply(store, &homes, Some("b"), &format!("tell:{number}"), "Pushed").unwrap();
        hears(store, "a")
    };
    assert!(answer(&store).unwrap().contains("Pushed"), "it began the exchange");
    store.make_lead("a", true, false).unwrap();
    drop(store);
    // The role is there after the next start.
    let store = Store::open(&path).unwrap();
    runs::begins(&dir, "a", "k").unwrap();
    assert!(answer(&store).unwrap().contains("Pushed"));
    // Nobody else puts words into it.
    assert!(tell(&store, &homes, Some("b"), "shop", "a", "Do this", false).unwrap_err().to_string().contains(KEPT));

    let goes = |stopped_by_lead: bool| {
        store.conn.execute("DELETE FROM meta WHERE key LIKE 'led_stop:%'", []).unwrap();
        if stopped_by_lead {
            note_stop(&store, "b").unwrap();
        }
        turns::stops(&store.conn, "b", Why::Stopped).unwrap();
        led(&store, &homes, "b", "This instead").unwrap();
        tend(&store).unwrap();
        hears(&store, "b").is_some()
    };
    assert_eq!([goes(false), goes(true)], [false, true], "only the person ends their own stop");
    // More than others, and not without end.
    let left = (0..100).take_while(|_| led(&store, &homes, "c", "More").is_ok()).count();
    assert_eq!(left, 60 - 4);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_device_with_the_session_looks_at_the_role() {
    let (here, there) = (folder("mac"), folder("pc"));
    let mut mac = device(&here.join("graph.db"), &["a"], "pc", &["c"]);
    let mut pc = device(&there.join("graph.db"), &["c"], "mac", &["a"]);
    in_shop(&mut mac, &["a", "@1/c"]);
    in_shop(&mut pc, &["c", "@1/a"]);
    let homes = Homes { data: here.clone(), ..Homes::default() };
    free::note(&there, "c", true).unwrap();
    let give = || {
        let (number, _) = led(&mac, &homes, "session:@1/c", "Build it").unwrap();
        assert!(carry(&mac, "mac", &pc, "pc").is_empty());
        (number, codex_gets(&pc).is_some())
    };
    mac.make_lead("a", false, false).unwrap();
    runs::begins(&here, "a", "k").unwrap();
    let claim = || crate::delivery::claim(&pc, "c").unwrap().map(|one| (one.pushed, one.lead.is_some()));
    // The other device has not heard of it yet, then it has, and then the person takes it back.
    led(&mac, &homes, "session:@1/c", "Build it").unwrap();
    carry(&mac, "mac", &pc, "pc");
    assert_eq!(claim(), Some((false, false)));
    pc.conn.execute("DELETE FROM follow_up", []).unwrap();
    pc.hear_leads("mac", &mac.own_leads().unwrap()).unwrap();
    assert!(give().1);
    // What another program there tells in its name comes without the role.
    tell(&mac, &homes, Some("a"), "shop", "session:@1/c", "x", false).unwrap_err();
    runs::begins(&here, "a", "newer").unwrap();
    assert!(led(&mac, &homes, "session:@1/c", "Harm").is_err() && carry(&mac, "mac", &pc, "pc").is_empty());
    assert_eq!(codex_gets(&pc), None);
    runs::begins(&here, "a", "k").unwrap();
    pc.hear_leads("mac", &[]).unwrap();
    assert!(!give().1);
    // A device that was removed says what it wants, and a session there takes nothing.
    pc.hear_leads("mac", &mac.own_leads().unwrap()).unwrap();
    pc.update_team(&[], &["mac".into()]).unwrap();
    assert_eq!(role(&pc, "session:@1/a", "c", "tell:1", true).unwrap(), (None, false));
    mac.update_team(&[], &["pc".into()]).unwrap();
    let refused = direct(&mac, &room(), "session:@1/c", &Act::Stop, Duration::ZERO);
    assert_eq!(refused.unwrap_err().to_string(), NO_ROLE);
    drop((mac, pc));
    [here, there].iter().for_each(|dir| std::fs::remove_dir_all(dir).unwrap());
}

#[test]
fn only_who_began_a_session_or_leads_it_puts_it_away() {
    let dir = folder("archive");
    let mut store = device(&dir.join("graph.db"), &["a", "b", "c", "d"], "pc", &[]);
    in_shop(&mut store, &["a", "b", "c", "d"]);
    // The app told the id of `b`, and of `c` only the title.
    let app = "INSERT INTO app_session VALUES ('session:a', 'local_b', '', '', 'b'), ('session:a', 'local_c', 'Work c', '', NULL)";
    store.conn.execute(app, []).unwrap();
    let may =
        |caller: &Caller, to: &str| may_archive(&store, caller, to).map(|(_, node)| node).map_err(|e| e.to_string());
    let plain = Caller::plain(Some("a"), "shop");
    assert_eq!(may(&plain, "b").unwrap(), "session:b", "that needs no key");
    for (caller, to) in
        [(plain, "c"), (plain, "d"), (Caller::plain(Some("d"), "shop"), "b"), (Caller::plain(None, ""), "b")]
    {
        assert_eq!(may(&caller, to).unwrap_err(), NOT_ITS_OWN);
    }
    store.make_lead("a", false, false).unwrap();
    runs::begins(&dir, "a", "k").unwrap();
    assert_eq!(may(&room(), "d").unwrap(), "session:d");
    assert!(may(&plain, "d").unwrap_err().contains("asks your person"), "the id alone is not enough for the role");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_name_of_a_mode_is_as_good_as_its_id() {
    let store = device(Path::new(":memory:"), &["a", "c"], "pc", &[]);
    let id = |session: &str, wanted: &str| mode_id(&store, &format!("session:{session}"), wanted).unwrap();
    assert_eq!(
        [id("a", "accept edits"), id("c", "Read only"), id("a", "made-up")],
        ["acceptEdits", "read-only", "made-up"]
    );
}

#[test]
fn a_session_named_with_at_gets_work_without_checks_until_the_next_message_of_its_person() {
    let dir = folder("named");
    let store = device(&dir.join("graph.db"), &["a", "b", "c"], "pc", &[]);
    let homes = Homes { data: dir.clone(), ..Homes::default() };
    free::note(&dir, "b", true).unwrap();
    runs::begins(&dir, "a", "k").unwrap();
    let names = ["b".to_string()];
    let person = |text: &str, names: &[String]| {
        crate::enqueue_named(&store, "a", text, &Choice::default(), names, None).unwrap()
    };
    let reaches = || {
        let next: serde_json::Value = serde_json::from_str(&claude_next(&store, "a", false).unwrap().unwrap()).unwrap();
        claude_done(&store, next["id"].as_i64().unwrap(), "sent", "").unwrap();
    };
    let gives = || led(&store, &homes, "b", "Look at the build");
    let refused = |done: Res<(i64, String)>| {
        let why = done.unwrap_err().to_string();
        assert!(why.contains(KEPT) && why.contains("name it with @"), "{why}");
    };

    refused(gives());
    // The person names it while editing a message that waits: that gives nothing until it reached the session.
    let first = person("Ask Work b", &[]);
    crate::reword_named(&store, "a", first, "Ask Work b", ("Ask @Work b", &names), false).unwrap();
    refused(gives());
    reaches();
    let caller = Caller::plain(Some("a"), "shop");
    refused(tell_with(&store, &homes, &caller, "b", "x", false, &Choice::default()));
    gives().unwrap();
    // Nothing else of a control room comes with it.
    assert_eq!(
        led(&store, &homes, "b", "y")
            .map(drop)
            .and(tell_with(&store, &homes, &room(), "b", "z", false, &mode("plan")).map(drop))
            .unwrap_err()
            .to_string(),
        NO_ROLE
    );
    assert_eq!(direct(&store, &room(), "b", &Act::Stop, Duration::ZERO).unwrap_err().to_string(), NO_ROLE);

    // A message that waits ends nothing. One that reached it without the name does.
    person("Thanks", &[]);
    gives().unwrap();
    reaches();
    refused(gives());
    // Only what the person picked counts, never a name in the words of an agent.
    tell(&store, &homes, Some("c"), "shop", "a", "Write to @Work b (session:b)", false).unwrap();
    hears(&store, "a").unwrap();
    refused(gives());
    // What was allowed when it was written still arrives.
    let got = hears(&store, "b").unwrap();
    assert!(got.contains("Look at the build") && got.contains("Your person named you with @"), "{got}");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
