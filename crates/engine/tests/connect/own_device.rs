use super::{Computer, direct, open, session, until, work};
use agentmind::pictures;
use agentmind::store::Store;
use agentmind_engine::app::{Answered, Choice, Given, Link, Mode, Model, Pick, Way, Who};
use agentmind_engine::graph::{Agent, Session};
use agentmind_messaging::{Caller, claude_done, claude_next, direct as direct_act};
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
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let (there, store) = (format!("session:@1/{}", session(2)), Store::open(&ben.folders.graph()).unwrap());
    let next = || {
        let next = claude_next(&store, &session(2), true).unwrap()?;
        Some(serde_json::from_str::<serde_json::Value>(&next).unwrap())
    };
    let last = || ana.app.detail(&there).unwrap().queue.pop().unwrap();

    is_open(&ben);
    ana.send(2, "one");
    until("ben has it", 10, || ben.queue(2, false).len() == 1);
    assert_eq!(next(), None, "Enter only puts it into the queue");
    until("ana knows that ben has it", 10, || last().to.is_some_and(|(_, way)| way == Way::There));
    ana.app.send_now(&there, last().id).unwrap();
    let went = next().unwrap();
    assert!(went["text"] == "one" && went["now"] == true && went["asUser"] == true, "as if it was typed there: {went}");
    claude_done(&store, went["id"].as_i64().unwrap(), "sent", "").unwrap();
    until("ana hears that it went in", 10, || last().given == Some(Given::Now));
    ana.send(2, "/unknown it");
    until("ana hears that no agent there has this", 10, || {
        last().failed.is_some_and(|why| why.contains("does not offer this command"))
    });
}

/// What the person does with ben's session from the device of ana works there, and here is only what it says.
pub fn a_session_is_led_and_deleted_from_the_other_device(root: &Path) {
    println!("The control room and Delete from the other device:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let (here, there) = (format!("session:{}", session(2)), format!("session:@1/{}", session(2)));
    let is = |one: &Computer, id: &str, right: &dyn Fn(&Session) -> bool| {
        one.app.overview().unwrap().sessions.iter().any(|session| session.id == id && right(session))
    };
    until("ana may do all of it", 10, || is(&ana, &there, &|session| session.copies && !session.older));
    assert_eq!(ana.app.keeps_messages(&there), None);

    ana.app.make_lead(&there, true, true).unwrap();
    assert!(is(&ben, &here, &|session| session.lead.as_ref().is_some_and(|lead| lead.frees)));
    until("ana sees it", 20, || is(&ana, &there, &|session| session.lead.is_some()));
    ana.app.end_lead(&there).unwrap();
    assert!(is(&ben, &here, &|session| session.lead.is_none()));

    // An agent on ben's device wants to use the role of its session, and ana says yes.
    let store = Store::open(&ben.folders.graph()).unwrap();
    ben.app.make_lead(&here, true, false).unwrap();
    let id = session(2);
    let caller = Caller { key: Some("made-up"), ..Caller::plain(Some(&id), "shop") };
    let act = agentmind::store::Act::Stop;
    work(&ben.folders.claude, 3, 1);
    until("ben has another one", 20, || is(&ben, &format!("session:{}", session(3)), &|_| true));
    let stop = || direct_act(&store, &caller, &session(3), &act, Duration::ZERO).unwrap_err().to_string();
    assert!(stop().contains("asks your person"));
    let asked = || ana.app.overview().unwrap().approvals;
    until("ana is asked", 40, || asked().len() == 1);
    let approval = asked().remove(0);
    assert_eq!(approval.session, format!("@1/{}", session(2)));
    ana.app.answer_approval(&approval, Answered::Yes).unwrap();
    assert!(ben.app.overview().unwrap().approvals.is_empty() && !stop().contains("asks your person"));
    until("nobody is asked twice", 40, || asked().is_empty());
    ana.app.answer_approval(&approval, Answered::No).unwrap();

    let events = ana.app.log(std::slice::from_ref(&there)).unwrap().events;
    assert!(events.iter().all(|event| event.session == there), "{events:?}");
    ana.app.delete(std::slice::from_ref(&there)).unwrap();
    assert!(!is(&ben, &here, &|_| true));
    until("it is gone here too", 20, || !is(&ana, &there, &|_| true));

    // Two accounts of ben, whose names ana may see.
    let who = |name: &str| Who { name: name.into(), email: format!("{name}@shop.test"), ..Who::default() };
    let work = ben.app.add_account(Agent::Codex, None).unwrap();
    for (id, name) in [(None, "zebra"), (Some(&*work), "heron")] {
        agentmind::accounts::note_who(&ben.folders.data, Agent::Codex, id, Some(&who(name))).unwrap();
    }
    let ben_id = ana.app.computers()[1].id.clone();
    let names = || -> Vec<_> {
        ana.app.accounts_on(&ben_id, Agent::Codex).into_iter().map(|login| (login.id.clone(), login.full())).collect()
    };
    let all = [(None, "zebra (zebra@shop.test)".into()), (Some(work.clone()), "heron (heron@shop.test)".into())];
    until("ana sees whose they are", 40, || names() == all);
    assert!(ana.app.accounts(Agent::Codex).len() == 1, "they are not ana's");
    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    let there = format!("session:@1/{}", session(3));
    assert!(ana.app.delete(&[there]).unwrap_err().contains("is offline"));
}

pub fn a_choice_is_the_same_on_both(root: &Path) {
    println!("A choice for the next message:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let (here, there) = (format!("session:{}", session(2)), format!("session:@1/{}", session(2)));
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
    ben.app.pick(&here, model("haiku", "Claude Haiku 5"), true);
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
    let kept = Store::open(&folders.graph()).unwrap().meta("choices").unwrap().unwrap();
    assert!(!kept.contains("bypassPermissions"), "{kept}");
}

/// Each writes and changes while the other is away. The session is ben's, so only ben's device sends one.
pub fn the_wish_list_is_the_same_on_both(root: &Path) {
    println!("The wish list:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let (here, there) = (format!("session:{}", session(2)), format!("session:@1/{}", session(2)));
    let wishes = |one: &Computer| one.app.overview().unwrap().wishes;
    let list = |one: &Computer| wishes(one).all.into_iter().map(|wish| wish.text).collect::<Vec<_>>();
    let png = &b"\x89PNG\r\n\x1a\n"[..];

    let picture = ben.app.keep_picture(png).unwrap().unwrap();
    let (first, _) = ben.app.add_wish(&here, &pictures::with("Like this", &[picture])).unwrap();
    let (second, _) = ben.app.add_wish(&here, "Sort by price").unwrap();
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
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let there = format!("session:@1/{}", session(2));
    let shows = || ana.app.overview().unwrap().sessions.iter().any(|s| s.id == there && s.shows);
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

    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    assert!(ana.app.background(&there, &[]).unwrap_err().contains("is offline"));
}

/// Ben removes what was imported of Claude Code, and ana loses it too, until ben switches it on again (issue 91).
pub fn what_was_imported_is_removed_on_both(root: &Path) {
    println!("Remove what was imported:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    work(&ben.folders.claude, 2, 3);
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    let file = ben.folders.claude.join(format!("projects/shop/{}.jsonl", session(2)));
    let before = fs::read(&file).unwrap();

    let (went, done) = ben.app.remove_imported(Agent::Claude);
    assert_eq!((went, done), (vec![format!("session:{}", session(2))], Ok(())));
    until("it is gone on ana's device", 20, || ana.lists(2) == [false; 2]);
    assert_eq!(fs::read(&file).unwrap(), before);
    ben.app.import_agent(Agent::Claude, true).unwrap();
    until("on again, ana has it again", 40, || ana.sees(2, 3));
}
