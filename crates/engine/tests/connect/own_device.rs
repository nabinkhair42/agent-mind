//! What a device of the same person can do that a teammate's cannot.

use super::{Computer, direct, open, session, until, work};
use agentmind::store::Store;
use agentmind_engine::app::{Choice, Given, Link, Mode, Model, Pick};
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
    for text in ["from a teammate", "from my own"] {
        let next = next().unwrap();
        assert!(next["text"].as_str().unwrap().ends_with(text) && next["now"] == true && next["asUser"] == true);
        claude_done(&store, next["id"].as_i64().unwrap(), "sent", "").unwrap();
    }
    until("ana hears that it went in", 10, || last().given == Some(Given::Now) && !foreign());
}

/// Ana chooses for a finished session of ben. He has it at once, and it is gone on both when his record shows it.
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

    // Each has to call the other device their own.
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

    // One that is offline tells it later, and what was chosen after that counts.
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

    // A message leaves with the model, and the session's record shows it.
    is_open(&ben);
    let opus = Choice { model: Some("opus".into()), ..Choice::default() };
    ana.app.send(&there, "with opus", &opus).unwrap();
    until("the message is there", 10, || ben.queue(2, false).len() == 1);
    let written = ben.folders.claude.join(format!("projects/shop/{}.jsonl", session(2)));
    let row = r#"{"type":"assistant","timestamp":"2026-01-02T04:05:05Z","requestId":"r","message":{"id":"m","model":"claude-opus-5-5","usage":{"input_tokens":4,"output_tokens":6},"content":[{"type":"text","text":"Done"}]}}"#;
    fs::write(&written, fs::read_to_string(&written).unwrap() + row + "\n").unwrap();
    until("the choice is gone on both", 30, || {
        [&ana, &ben].iter().for_each(|one| drop(one.app.overview().unwrap())); // As the window does after each change.
        is(&ben, &here, &["acceptEdits"]) && is(&ana, &there, &["acceptEdits"])
    });
    let context = ana.app.context(&there).unwrap().expect("ben's record has numbers");
    assert_eq!(Some(context.used()), ben.app.context(&here).unwrap().map(|own| own.used()));
    mine(&ben, false);
    assert!(is(&ben, &here, &[]), "what a device chose ends with \"My device\"");
    let kept = Store::open(&folders.graph()).unwrap().meta("choices").unwrap().unwrap();
    assert!(!kept.contains("bypassPermissions"), "{kept}");
}
