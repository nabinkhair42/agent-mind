use super::{Computer, direct, open, session, until, work};
use agentmind::pictures;
use agentmind::store::Store;
use agentmind_engine::app::{Choice, Given, Link, Mode, Model, Pick, Way};
use agentmind_messaging::{claude_done, claude_next};
use std::fs;
use std::path::Path;
use std::time::Duration;

/// The add-on runs in the session of ben, so nobody else brings it anything.
fn is_open(ben: &Computer) {
    fs::create_dir_all(ben.folders.data.join("claude")).unwrap();
    fs::write(ben.folders.data.join(format!("claude/{}.alive", session(2))), "joins 2").unwrap();
}

/// The turn runs all the time. What the add-on in the session asks for then stands in for it.
pub fn its_words_join_the_running_turn(root: &Path) {
    println!("Words from the person's own device:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let (there, store) = (format!("session:@1/{}", session(2)), Store::open(&ben.folders.graph()).unwrap());
    let next = || {
        let next = claude_next(&store, &session(2), true).unwrap()?;
        Some(serde_json::from_str::<serde_json::Value>(&next).unwrap())
    };
    let mine = |mine| ben.app.set_mine(&ben.app.computers()[1].id.clone(), mine).unwrap();
    let last = || ana.app.detail(&there).unwrap().queue.pop().unwrap();
    let foreign = || ana.app.overview().unwrap().sessions.iter().any(|s| s.id == there && s.foreign);

    is_open(&ben);
    ana.send(2, "from a teammate");
    until("ben has it", 10, || ben.queue(2, false).len() == 1);
    assert_eq!((next(), last().given), (None, None), "it waits for the end of the turn");
    until("ana knows why", 10, foreign);

    mine(true);
    ana.send(2, "from my own");
    until("ben has the second", 10, || ben.queue(2, false).len() == 2);
    mine(false);
    assert_eq!(next(), None, "it is no longer an own one");
    mine(true);
    assert_eq!(next(), None, "Enter only puts it into the queue");
    until("ana knows that ben has it", 10, || last().to.is_some_and(|(_, way)| way == Way::There));
    ana.app.send_now(&there, last().id).unwrap();
    let went = next().unwrap();
    assert!(went["text"].as_str().unwrap().ends_with("from my own") && went["now"] == true && went["asUser"] == true);
    claude_done(&store, went["id"].as_i64().unwrap(), "sent", "").unwrap();
    assert_eq!(next(), None, "the other one still waits");
    until("ana hears that it went in", 10, || last().given == Some(Given::Now) && !foreign());
}

pub fn a_choice_is_the_same_on_both(root: &Path) {
    println!("A choice for the next message:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let (here, there) = (format!("session:{}", session(2)), format!("session:@1/{}", session(2)));
    let mine = |one: &Computer, mine| one.app.set_mine(&one.app.computers()[1].id.clone(), mine).unwrap();
    let model =
        |id: &str, name: &str| Pick::Model(Model { id: id.into(), name: name.into(), ..Model::default() }, None);
    let mode = |id: &str, name: &str| Pick::Mode(Mode { id: id.into(), name: name.into(), about: String::new() });
    let ids = |one: &Computer, id: &str| {
        let picks = one.app.picks(id)?;
        let mut ids: Vec<_> = picks.iter().map(|pick| pick.choice()).map(|c| c.model.or(c.mode).unwrap()).collect();
        ids.sort();
        Some(ids)
    };
    let is = |one: &Computer, id: &str, want: &[&str]| ids(one, id).is_some_and(|ids| ids == want);

    ben.app.overview().unwrap();
    for (ana_says, ben_says) in [(false, false), (true, false), (false, true)] {
        mine(&ana, ana_says);
        mine(&ben, ben_says);
        ana.app.pick(&there, model("sonnet", "Claude Sonnet 5"), true);
        ben.app.pick(&here, model("haiku", "Claude Haiku 5"), true);
        std::thread::sleep(Duration::from_secs(4));
        assert_eq!(ids(&ana, &there), None, "a teammate hears nothing");
        assert!(is(&ben, &here, &["haiku"]), "and changes nothing");
    }
    mine(&ana, true);
    until("ana has what ben chose", 40, || is(&ana, &there, &["haiku"]));

    ana.app.pick(&there, model("opus", "Claude Opus 5.5"), true);
    ana.app.pick(&there, mode("bypassPermissions", "Plan"), true);
    assert!(is(&ana, &there, &["bypassPermissions", "opus"]), "at once");
    until("ben has both", 3, || is(&ben, &here, &["bypassPermissions", "opus"]));
    let named = ben.app.picks(&here).unwrap().into_iter().find_map(|pick| match pick {
        Pick::Mode(mode) => Some((mode.name.clone(), mode.is_unchecked())),
        Pick::Model(..) => None,
    });
    assert_eq!(named, Some(("Bypass permissions".into(), true)), "it cannot pass for another one");
    ben.app.pick(&here, mode("bypassPermissions", ""), false);
    until("ben took one back", 3, || is(&ana, &there, &["opus"]));

    let folders = ana.folders.clone();
    drop(ana);
    ben.app.pick(&here, mode("plan", "Plan"), true);
    let ana = open(root, "ana", &network);
    until("ana is back and has it", 30, || {
        ana.app.overview().unwrap();
        is(&ana, &there, &["opus", "plan"])
    });
    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    assert_eq!(ids(&ana, &there), None);
    ana.app.pick(&there, mode("acceptEdits", "Accept edits"), true);
    std::thread::sleep(Duration::from_secs(1)); // It is saved.
    drop(ana);
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    until("ben hears it after both were closed", 30, || is(&ben, &here, &["acceptEdits", "opus"]));

    is_open(&ben);
    let opus = Choice { model: Some("opus".into()), ..Choice::default() };
    ana.app.send(&there, "with opus", &opus).unwrap();
    until("the message is there", 10, || ben.queue(2, false).len() == 1);
    let written = ben.folders.claude.join(format!("projects/shop/{}.jsonl", session(2)));
    let row = r#"{"type":"assistant","timestamp":"2026-01-02T04:05:05Z","requestId":"r","message":{"id":"m","model":"claude-opus-5-5","usage":{"input_tokens":4,"output_tokens":6},"content":[{"type":"text","text":"Done"}]}}"#;
    fs::write(&written, fs::read_to_string(&written).unwrap() + row + "\n").unwrap();
    until("the choice is gone on both", 30, || {
        [&ana, &ben].iter().for_each(|one| drop(one.app.overview().unwrap()));
        is(&ben, &here, &["acceptEdits"]) && is(&ana, &there, &["acceptEdits"])
    });
    let context = ana.app.context(&there).unwrap().expect("ben's record has numbers");
    assert_eq!(Some(context.used()), ben.app.context(&here).unwrap().map(|own| own.used()));
    mine(&ben, false);
    assert!(is(&ben, &here, &[]), "what a device chose ends with \"My device\"");
    let kept = Store::open(&folders.graph()).unwrap().meta("choices").unwrap().unwrap();
    assert!(!kept.contains("bypassPermissions"), "{kept}");
}

/// Each writes and changes while the other is away. The session is ben's, so only ben's device sends one.
pub fn the_wish_list_is_the_same_on_both(root: &Path) {
    println!("The wish list:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let (here, there) = (format!("session:{}", session(2)), format!("session:@1/{}", session(2)));
    let mine = |one: &Computer| one.app.set_mine(&one.app.computers()[1].id.clone(), true).unwrap();
    let wishes = |one: &Computer| one.app.overview().unwrap().wishes;
    let list = |one: &Computer| wishes(one).all.into_iter().map(|wish| wish.text).collect::<Vec<_>>();
    let png = &b"\x89PNG\r\n\x1a\n"[..];

    assert!(ana.app.add_wish(&there, "for a teammate").is_err());
    let picture = ben.app.keep_picture(png).unwrap().unwrap();
    let (first, _) = ben.app.add_wish(&here, &pictures::with("Like this", &[picture])).unwrap();
    let (second, _) = ben.app.add_wish(&here, "Sort by price").unwrap();
    mine(&ben);
    std::thread::sleep(Duration::from_secs(4));
    assert!(list(&ana).is_empty(), "a teammate hears nothing");
    mine(&ana);
    until("ana has both, in the same order", 40, || list(&ana).len() == 2 && list(&ana)[1] == "Sort by price");
    let copies = ana.app.copies(&list(&ana)[0]);
    assert_eq!(fs::read(copies[0].1.as_ref().unwrap()).unwrap(), png);
    assert_eq!((wishes(&ana).at, &wishes(&ana).all[0].session), (wishes(&ben).at, &session(2)));

    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    ana.app.drop_wish(&first).unwrap();
    ana.app.keep_wish(&second, &there, "", "Sort by price and name").unwrap();
    ana.app.add_wish(&there, "from ana").unwrap();
    ana.app.pause_wishes(std::slice::from_ref(&there), true).unwrap();
    drop(ana);
    let ben = open(root, "ben", &network);
    ben.app.add_wish(&here, "from ben").unwrap();
    ben.app.move_wish(&second, None).unwrap();
    let ana = open(root, "ana", &network);
    let all = ["from ana", "from ben", "Sort by price and name"];
    until("nothing is lost", 40, || list(&ana) == all && list(&ben) == all && wishes(&ben).paused == [session(2)]);

    ana.app.start_wish(&there, &second).unwrap();
    until("ben's device sends it", 40, || ben.queue(2, false).iter().any(|one| one.0 == "Sort by price and name"));
    until("it is gone on both", 40, || [&ana, &ben].iter().all(|one| list(one) == all[..2]));
    assert!(ana.queue(2, true).is_empty());
}

/// Ben's session has a command that failed and one that goes on. Ana sees both and ends the second one.
pub fn what_runs_behind_is_shown_and_ended(root: &Path) {
    println!("Commands in the background:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    let printed = root.join("tasks/one.output");
    fs::create_dir_all(printed.parent().unwrap()).unwrap();
    fs::write(&printed, "running 2 tests\npassword=zebrafish1\n").unwrap();
    let row = |who: &str, more: serde_json::Value| {
        let mut row = serde_json::json!({ "type": who, "timestamp": "2026-01-02T03:04:07Z", "cwd": "/made/up" });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        format!("{row}\n")
    };
    let begins = |id: &str| {
        let input = serde_json::json!({ "command": format!("make {id}"), "description": format!("Run {id}") });
        let call = serde_json::json!({ "type": "tool_use", "id": id, "name": "Bash", "input": input });
        let back = serde_json::json!({ "type": "tool_result", "tool_use_id": id, "content": "Running" });
        let came = serde_json::json!({ "backgroundTaskId": id, "backgroundOutputPath": printed });
        row("assistant", serde_json::json!({ "message": { "content": [call] } }))
            + &row("user", serde_json::json!({ "message": { "content": [back] }, "toolUseResult": came }))
    };
    let failed = "<task-notification><task-id>one</task-id><status>failed</status><summary>exit code 101</summary></task-notification>";
    let failed = row("queue-operation", serde_json::json!({ "operation": "enqueue", "content": failed }));
    let written = ben.folders.claude.join(format!("projects/shop/{}.jsonl", session(2)));
    let rows = fs::read_to_string(&written).unwrap() + &begins("one") + &begins("two") + &failed;
    fs::write(&written, rows).unwrap();
    is_open(&ben);
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let there = format!("session:@1/{}", session(2));
    let shows = || ana.app.overview().unwrap().sessions.iter().any(|s| s.id == there && s.shows);
    let mine = |mine| ben.app.set_mine(&ben.app.computers()[1].id.clone(), mine).unwrap();

    let refused = ana.app.background(&there, &[]).unwrap_err();
    assert!(refused.contains("does not know that this device is yours") && !shows(), "{refused}");
    assert!(ana.app.end_background(&there, "two").is_err());
    mine(true);
    until("ana may see it", 10, shows);
    let all = ana.app.background(&there, &["one".into()]).unwrap();
    let names: Vec<_> = all.iter().map(|(task, output)| (&*task.name, task.code, output.is_some())).collect();
    assert_eq!(names, [("Run two", None, false), ("Run one", Some(101), true)]);
    let output = all[1].1.clone().unwrap();
    assert_eq!(output.asked, "make one");
    assert_eq!(output.text.as_deref(), Some("running 2 tests\npassword=[secret removed: password]"));

    // The add-on in the session of ben ends it, and this stands in for it.
    let signal = |name: &str| ben.folders.data.join(format!("claude/{}.{name}", session(2)));
    is_open(&ben);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            until("the add-on hears it", 10, || {
                fs::read_to_string(signal("stop")).is_ok_and(|asked| asked == "task-two")
            });
            fs::remove_file(signal("stop")).unwrap();
            fs::write(signal("stopped"), "ended two").unwrap();
        });
        ana.app.end_background(&there, "two").unwrap();
    });
    assert_eq!(fs::read_to_string(signal("ended")).unwrap(), "two");
    assert!(ana.app.end_background(&there, "--two").is_err());

    mine(false);
    until("ana may not any more", 10, || !shows());
    assert!(ana.app.background(&there, &[]).is_err());
    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    assert!(ana.app.background(&there, &[]).unwrap_err().contains("is offline"));
}
