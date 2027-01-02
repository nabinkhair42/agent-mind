use super::*;
use crate::app::App;
use crate::graph::Starter;
use agentmind::ingest::{Agent, Ingester};
use agentmind::store::Store;
use agentmind_engine::Folders;
use serde_json::{Value, json};

fn session(id: &str, project: &str, at: i64, state: State) -> Arc<Session> {
    Arc::new(Session {
        id: id.into(),
        title: id.into(),
        project: project.into(),
        at: at * 60,
        state,
        ..Default::default()
    })
}

/// One that `by` began.
fn child(id: &str, by: &str, project: &str, at: i64, state: State) -> Arc<Session> {
    let started_by = Some(Starter { id: by.into(), title: by.into() });
    Arc::new(Session { started_by, ..(*session(id, project, at, state)).clone() })
}

fn kept(pinned: &[&str], folded: &[&str]) -> Kept {
    let mut kept = Kept::default();
    pinned.iter().for_each(|id| kept.pin(id));
    folded.iter().for_each(|id| kept.fold(id));
    kept
}

fn ids(sessions: &[Arc<Session>]) -> String {
    sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(",")
}

/// `-` stands before a child, and what is hidden behind a folded row in brackets.
fn read(lines: Vec<Line>) -> String {
    let name = |line| match line {
        Line::Pinned => "Pinned".into(),
        Line::Projects => "Projects".into(),
        Line::Project { name, open, behind } if behind.is_empty() => format!("{name}:{open}"),
        Line::Project { name, open, behind } => format!("{name}:{open}[{}]", ids(&behind)),
        Line::Session(s, Place::Child) => format!("-{}", s.id),
        Line::Session(s, Place::Parent { folded: true, behind }) => format!("{}[{}]", s.id, ids(&behind)),
        Line::Session(s, _) => s.id.clone(),
        Line::Rest { open, child, .. } => format!("{}rest:{open}", if child { "-" } else { "" }),
        Line::More { count, open } => format!("more:{count}:{open}"),
    };
    lines.into_iter().map(name).collect::<Vec<_>>().join(" ")
}

#[test]
fn projects_follow_the_board_and_pinned_sessions_come_first_in_their_own() {
    let sessions = [
        session("old", "shop", 1, State::Closed),
        session("done", "blog", 9, State::Closed),
        session("ready", "api", 8, State::Ready),
        session("busy", "shop", 2, State::Working),
    ];
    let names =
        |pinned: &[&str], current| read(lines(&sessions, &kept(pinned, &[]), current, None, &Unfolded::default()));
    assert_eq!(names(&[], None), "shop:1 busy old api:1 ready blog:0 done");
    // In the order of the pins, and the projects stay where they are.
    assert_eq!(names(&["done", "old", "gone", "busy"], None), "shop:1 old busy api:1 ready blog:0 done");
}

#[test]
fn a_project_shows_its_open_and_latest_sessions_until_all_are_asked_for() {
    let mut sessions: Vec<_> = (1..=7).map(|at| session(&format!("f{at}"), "shop", at, State::Closed)).collect();
    let mut unfolded = Unfolded::default();
    assert_eq!(read(lines(&sessions, &Kept::default(), None, None, &unfolded)), "shop:0 f7 f6 f5 f4 f3 rest:false");
    // The one on screen and a pinned one always have a row, and a single one needs no other row to stand behind.
    assert_eq!(
        read(lines(&sessions, &Kept::default(), Some("f1"), None, &unfolded)),
        "shop:0 f7 f6 f5 f4 f1 rest:false"
    );
    assert_eq!(read(lines(&sessions, &kept(&["f1"], &[]), None, None, &unfolded)), "shop:0 f1 f7 f6 f5 f4 rest:false");
    assert_eq!(read(lines(&sessions[1..], &Kept::default(), None, None, &unfolded)), "shop:0 f7 f6 f5 f4 f3 f2");
    sessions.extend((1..=6).map(|at| session(&format!("w{at}"), "shop", at, State::Working)));
    assert_eq!(read(lines(&sessions, &Kept::default(), None, None, &unfolded)), "shop:6 w6 w5 w4 w3 w2 w1 rest:false");
    unfolded.sessions.insert("shop".into());
    assert_eq!(
        read(lines(&sessions, &Kept::default(), None, None, &unfolded)),
        "shop:6 w6 w5 w4 w3 w2 w1 f7 f6 f5 f4 f3 f2 f1 rest:true"
    );
}

#[test]
fn a_folded_project_lists_only_the_session_on_screen() {
    let mut sessions: Vec<_> = (1..=7).map(|at| session(&format!("f{at}"), "shop", at, State::Closed)).collect();
    sessions.push(session("ready", "api", 8, State::Ready));
    let rows = |pinned: &[&str], current| {
        read(lines(&sessions, &kept(pinned, &["shop"]), current, None, &Unfolded::default()))
    };
    assert_eq!(rows(&[], None), "api:1 ready shop:0[f7,f6,f5,f4,f3,f2,f1]");
    assert_eq!(rows(&["f2"], Some("f1")), "api:1 ready shop:0[f2,f7,f6,f5,f4,f3] f1");
}

#[test]
fn many_projects_stand_behind_the_last_row() {
    let mut sessions = vec![session("busy", "shop", 1, State::Working)];
    sessions.extend(
        "abcdefgh"
            .chars()
            .enumerate()
            .map(|(ix, id)| session(&id.to_string(), &id.to_uppercase().to_string(), 20 - ix as i64, State::Closed)),
    );
    let rows = |pinned: &[&str], current, project, projects| {
        let kept = kept(pinned, &[]);
        let rows = lines(&sessions, &kept, current, project, &Unfolded { projects, ..Unfolded::default() });
        read(rows.into_iter().filter(|line| !matches!(line, Line::Session(..))).collect())
    };
    assert_eq!(rows(&[], None, None, false), "shop:1 A:0 B:0 C:0 D:0 more:4:false");
    // The row goes to the end, and a click on a project moves nothing.
    assert_eq!(rows(&[], None, None, true), "shop:1 A:0 B:0 C:0 D:0 E:0 F:0 G:0 H:0 more:4:true");
    assert_eq!(rows(&[], None, Some("G"), true), rows(&[], None, None, true));
    // A pin and the page on screen are always listed.
    assert_eq!(rows(&["h"], None, Some("G"), false), "shop:1 G:0 H:0 A:0 B:0 more:4:false");
    assert_eq!(rows(&[], Some("f"), None, false), "shop:1 F:0 A:0 B:0 C:0 more:4:false");
    // Pinned projects have a heading, in the order of their pins, and one that is gone changes nothing.
    let pins = ["H", "gone", "B"].map(project_pin);
    let pins = pins.each_ref().map(|pin| pin.as_str());
    assert_eq!(rows(&pins, None, None, false), "Pinned H:0 B:0 Projects shop:1 A:0 C:0 more:4:false");
    // The others have theirs only when there are some, listed or not.
    let pins = ["A", "B", "C", "D", "E"].map(project_pin);
    let kept = kept(&pins.each_ref().map(|pin| pin.as_str()), &[]);
    let rows = |sessions: &[Arc<Session>]| read(lines(sessions, &kept, None, None, &Unfolded::default()));
    assert_eq!(rows(&sessions[1..2]), "Pinned A:0 a");
    assert_eq!(rows(&sessions[1..]), "Pinned A:0 a B:0 b C:0 c D:0 d E:0 e Projects more:3:false");
    // For two it is not worth it.
    assert_eq!(
        read(lines(&sessions[..7], &Kept::default(), None, None, &Unfolded::default())),
        "shop:1 busy A:0 a B:0 b C:0 c D:0 d E:0 e F:0 f"
    );
}

#[test]
fn sessions_stand_below_the_one_that_began_them() {
    let mut sessions = vec![
        session("lead", "shop", 1, State::Closed),
        child("old", "lead", "shop", 3, State::Closed),
        child("new", "lead", "api", 5, State::Closed),
        child("deep", "new", "blog", 4, State::Closed),
        session("other", "shop", 4, State::Closed),
        session("alone", "api", 2, State::Closed),
    ];
    let rows = |sessions: &[Arc<Session>], pinned: &[&str], folded: &[&str], current| {
        read(lines(sessions, &kept(pinned, folded), current, None, &Unfolded::default()))
    };
    // The newest first, of any project and any depth, each once. The family has one place, and a project whose sessions
    // all stand elsewhere comes last.
    assert_eq!(rows(&sessions, &[], &[], None), "shop:0 lead -new -deep -old other api:0 alone blog:0");
    assert_eq!(rows(&sessions, &[], &["lead"], None), "shop:0 lead[new,deep,old] other api:0 alone blog:0");
    assert_eq!(rows(&sessions, &[], &["lead"], Some("old")), "shop:0 lead[new,deep] -old other api:0 alone blog:0");
    assert_eq!(rows(&sessions, &[], &["shop"], Some("old")), "shop:0[lead,new,deep,other] old api:0 alone blog:0");
    // A pinned child stands with the pins of its own project, with its own children.
    assert_eq!(rows(&sessions, &["alone", "new"], &[], None), "api:0 alone new -deep shop:0 other lead -old blog:0");
    assert_eq!(rows(&sessions, &["other", "lead"], &[], None), "shop:0 other lead -new -deep -old api:0 alone blog:0");
    // So does a moved child in the chosen project.
    let mut moved = kept(&[], &[]);
    moved.move_to(&sessions[2], "blog");
    let lines = lines(&moved.named(&sessions), &moved, None, None, &Unfolded::default());
    assert_eq!(read(lines), "blog:0 new -deep shop:0 other lead -old api:0 alone");
    // Without the one that began it, each is a normal row again.
    assert_eq!(rows(&sessions[1..], &[], &[], None), "api:0 new -deep alone shop:0 other old blog:0");
    // One that works brings all of them up.
    sessions[1] = child("old", "lead", "shop", 3, State::Working);
    sessions[4] = session("other", "shop", 9, State::Ready);
    assert_eq!(rows(&sessions, &[], &[], None), "shop:2 lead -new -deep -old other api:0 alone blog:0");
    // The first one of a chat can have begun them.
    sessions[0] =
        Arc::new(Session { earlier: vec!["lead".into()], ..(*session("next", "shop", 1, State::Closed)).clone() });
    assert_eq!(rows(&sessions, &[], &[], None), "shop:2 next -new -deep -old other api:0 alone blog:0");
    // Nothing rules out a circle, and none of them may be lost in it.
    let circle = [child("a", "b", "shop", 1, State::Closed), child("b", "a", "shop", 2, State::Closed)];
    assert_eq!(rows(&circle, &[], &[], None), "shop:0 b a");
}

#[test]
fn a_session_shows_the_open_and_the_latest_that_it_began() {
    let mut sessions = vec![session("lead", "shop", 1, State::Ready), child("busy", "lead", "shop", 1, State::Working)];
    sessions.extend((2..=8).map(|at| child(&format!("f{at}"), "lead", "shop", at, State::Closed)));
    let mut unfolded = Unfolded::default();
    let rows = |unfolded: &Unfolded| read(lines(&sessions, &Kept::default(), None, None, unfolded));
    assert_eq!(rows(&unfolded), "shop:2 lead -f8 -f7 -f6 -f5 -busy -rest:false");
    unfolded.sessions.insert("lead".into());
    assert_eq!(rows(&unfolded), "shop:2 lead -f8 -f7 -f6 -f5 -f4 -f3 -f2 -busy -rest:true");
}

#[test]
fn a_control_room_shows_only_what_goes_on_and_folds_the_done_ones() {
    let lead =
        Arc::new(Session { lead: Some(Default::default()), ..(*session("lead", "shop", 1, State::Ready)).clone() });
    let mut sessions = vec![lead, child("busy", "lead", "shop", 1, State::Working)];
    sessions.extend((2..=4).map(|at| child(&format!("f{at}"), "lead", "shop", at, State::Closed)));
    sessions.push(child("deep", "f2", "shop", 5, State::Closed));
    let mut unfolded = Unfolded::default();
    let lines = |unfolded: &Unfolded| lines(&sessions, &Kept::default(), None, None, unfolded);
    assert_eq!(read(lines(&unfolded)), "shop:2 lead -busy -rest:false");
    assert!(lines(&unfolded).iter().any(|line| matches!(line, Line::Rest { done: Some(4), .. })), "4 done");
    unfolded.sessions.insert("lead".into());
    assert_eq!(read(lines(&unfolded)), "shop:2 lead -deep -f4 -f3 -f2 -busy -rest:true");
    let archived = |id: &str| id == "f3";
    assert_eq!(
        ids(&done_below(&sessions, "lead", archived)),
        "f2,f4,deep",
        "what works stays, and so does an archived one"
    );
}

#[test]
fn rows_keep_their_places_while_they_are_held() {
    let rows = |sessions: &[Arc<Session>]| lines(sessions, &Kept::default(), None, None, &Unfolded::default());
    let before = [
        session("a", "shop", 9, State::Working),
        child("a1", "a", "shop", 9, State::Working),
        session("b", "shop", 8, State::Working),
        session("done", "shop", 1, State::Closed),
        session("p", "api", 2, State::Working),
    ];
    let old = rows(&before);
    assert_eq!(read(old.clone()), "shop:3 a -a1 b done api:1 p");
    // `b` did something, `p` is done, `new` and `a2` are new, and `asks` was in no list.
    let after = [
        session("a", "shop", 9, State::Working),
        child("a1", "a", "shop", 9, State::Closed),
        child("a2", "a", "shop", 12, State::Working),
        session("b", "shop", 11, State::Working),
        session("new", "shop", 10, State::Working),
        session("p", "api", 2, State::Closed),
        session("asks", "blog", 1, State::NeedsYou),
    ];
    assert_eq!(read(rows(&after)), "blog:1 asks shop:4 a -a2 -a1 b new api:0 p");
    let held = |grows| hold(&old, rows(&after), &after, grows);
    assert_eq!(read(held(false)), "shop:4 a -a1 b done api:0 p", "a button is down");
    assert_eq!(read(held(true)), "blog:1 asks shop:4 a -a2 -a1 b new done api:0 p");
    // The marks are those of now.
    assert!(held(false).contains(&Line::Session(after[1].clone(), Place::Child)));
    assert!(same_places(&old, &held(false)) && !same_places(&old, &held(true)));
    assert_eq!(read(hold(&[], rows(&after), &after, true)), read(rows(&after)), "there was nothing to hold");
    // A heading comes in where it belongs.
    let pinned = |sessions: &[Arc<Session>]| {
        lines(sessions, &kept(&[&project_pin("api")], &[]), None, None, &Unfolded::default())
    };
    let alone = pinned(&before[4..]);
    assert_eq!(read(alone.clone()), "Pinned api:1 p");
    assert_eq!(read(hold(&alone, pinned(&before), &before, true)), "Pinned api:1 p Projects shop:3 a -a1 b done");
    // A chat that another provider goes on with keeps its one row.
    let next = [Arc::new(Session { earlier: vec!["b".into()], ..(*session("c", "shop", 12, State::Working)).clone() })];
    assert_eq!(read(hold(&rows(&before[2..3]), rows(&next), &next, true)), "shop:1 c");
}

#[test]
fn the_mark_that_matters_most_stands_for_the_others() {
    let failed =
        Arc::new(Session { failed: Some("made up".into()), ..(*session("failed", "shop", 1, State::Ready)).clone() });
    let all = [
        session("done", "shop", 1, State::Closed),
        session("works", "shop", 1, State::Working),
        session("unread", "shop", 1, State::Ready),
        failed,
        session("asks", "shop", 1, State::NeedsYou),
    ];
    let first = |n: usize| foremost(all[..n].iter(), &["unread".into()].into()).map(|s| s.id.clone());
    assert_eq!(first(1), None, "it has no mark");
    assert_eq!([2, 3, 4, 5].map(|n| first(n).unwrap()), ["works", "unread", "failed", "asks"]);
}

/// From the record that Claude's app leaves in the session that began others.
#[test]
fn what_claudes_app_began_stands_below_its_session_from_the_first_turn_on() {
    let data = std::env::temp_dir().join(format!("agentmind-app-began-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    agentmind_engine::app::without_agents();
    let app = App::open(Folders { data: data.clone(), ..Folders::default() }).unwrap();
    let mut store = Store::open(&data.join("graph.db")).unwrap();
    let id = |n: u8| format!("{n:08}-0000-4000-8000-000000000000");
    // The minute is the time of all these rows.
    let mut write = |n: u8, minute: u8, rows: &[Value]| {
        let path = data.join(format!("{}.jsonl", id(n)));
        let mut all = std::fs::read_to_string(&path).unwrap_or_default();
        for row in rows {
            let mut row = row.clone();
            row["timestamp"] = json!(format!("2026-03-01T10:{minute:02}:00Z"));
            row["cwd"] = json!("/none/shop");
            all += &format!("{row}\n");
        }
        std::fs::write(&path, all).unwrap();
        Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    };
    let user = |text: &str| json!({ "type": "user", "message": { "content": text } });
    let named = |title: &str| [user("Go"), json!({ "type": "custom-title", "customTitle": title })];
    let starts = |title: &str| {
        let input = json!({ "initiation": "user_asked", "title": title, "prompt": "Go" });
        let call =
            json!({ "type": "tool_use", "id": title, "name": "mcp__ccd_session__start_session", "input": input });
        let said = format!("Started session \"{title}\" (session_id: local_{title}, name: x).");
        let result =
            json!({ "type": "tool_result", "tool_use_id": title, "content": [{ "type": "text", "text": said }] });
        [("assistant", call), ("user", result)]
            .map(|(who, part)| json!({ "type": who, "message": { "content": [part] } }))
    };
    let rows = |folded: &[&str]| {
        let sessions = app.overview().unwrap().sessions;
        let rows = lines(&sessions, &kept(&[], folded), None, None, &Unfolded::default());
        let mut text = read(rows.into_iter().filter(|line| matches!(line, Line::Session(..))).collect());
        for session in &sessions {
            text = text.replace(&session.id, &session.title);
        }
        text
    };

    write(1, 0, &[user("Lead"), json!({ "type": "custom-title", "customTitle": "Lead" })]);
    write(1, 1, &[starts("Draw"), starts("Paint")].concat());
    write(2, 2, &named("Draw"));
    assert_eq!(rows(&[]), "Lead -Draw", "only the title tells it while the first turn runs");
    // Two have this title, so it tells nothing until the app names the session.
    write(3, 3, &named("Paint"));
    write(4, 4, &named("Paint"));
    assert_eq!(rows(&[]), "Paint Paint Lead -Draw");
    let ended = |title: &str, n: u8| {
        user(&format!(
            "The session \"{title}\" you started (local_{title}) finished a turn. Its Claude Code session is {}.",
            id(n)
        ))
    };
    write(1, 5, &[ended("Draw", 2), ended("Paint", 3)]);
    assert_eq!(rows(&[]), "Lead -Paint -Draw Paint");
    assert_eq!(rows(&[&format!("session:{}", id(1))]), "Lead[Paint,Draw] Paint");

    drop((app, store));
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn while_the_first_import_fills_the_list_no_row_moves() {
    let rows = |sessions: &[Arc<Session>]| lines(sessions, &Kept::default(), None, None, &Unfolded::default());
    let before = [session("s9", "shop", 9, State::Closed)];
    let old = rows(&before);
    let after = [
        session("s9", "shop", 9, State::Closed),
        session("s5", "shop", 5, State::Closed),
        session("b10", "blog", 10, State::Closed),
        session("w", "api", 1, State::Working),
        session("seen", "shop", 3, State::Closed),
    ];
    let fills = |current| read(filling(&old, rows(&after), &after, current));
    assert_eq!(read(rows(&after)), "api:1 w blog:0 b10 shop:0 s9 s5 seen");
    // A new project comes at the end, with its newest. An older one of a project above waits, but not an open one.
    assert_eq!(fills(None), "shop:0 s9 api:1 w blog:0 b10");
    assert_eq!(fills(Some("seen")), "shop:0 s9 seen api:1 w blog:0 b10", "the one on screen");
    assert_eq!(read(filling(&old, rows(&after[..2]), &after[..2], None)), "shop:0 s9 s5", "its project is the last");
    assert_eq!(read(filling(&[], rows(&after), &after, None)), read(rows(&after)), "it fills from nothing");
}
