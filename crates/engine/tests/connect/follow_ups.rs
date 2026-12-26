//! Follow-ups for a computer that is closed.

use super::{Computer, direct, open, row, session, timed, until, why_not, work};
use agentmind_engine::app::{Choice, HERE, Link, Way};
use std::path::Path;
use std::time::{Duration, Instant};

pub fn follow_ups_wait(root: &Path) {
    println!("Follow-ups for a computer that is closed:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    ben.app.set_name("Ben").unwrap();
    work(&ben.folders.claude, 2, 3);
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    let there = format!("session:@1/{}", session(2));
    let blocked = |ana: &Computer| why_not(ana, &there);
    assert!(blocked(&ana).contains("was finished when Ben was last online"), "{}", blocked(&ana));
    timed("four are written", || ["one", "two", "three", "four"].iter().for_each(|text| ana.send(2, text)));
    std::thread::sleep(Duration::from_secs(4)); // Nothing happens to them.
    let queue = ana.app.detail(&there).unwrap().queue;
    assert!(queue.iter().all(|f| f.editable && f.to == Some(("Ben".into(), Way::Here)) && f.at.is_some()), "{queue:?}");
    ana.app.reword(&there, queue[1].id, "two", "2").unwrap();
    ana.app.remove_followup(&there, queue[2].id).unwrap();
    // Until they leave, they can change places.
    ana.app.move_followup(&there, queue[3].id, Some(queue[1].id)).unwrap();
    assert_eq!(ana.queue(2, true), ["one", "four", "2"].map(|text| row(text, Some(Way::Here))));
    ana.app.move_followup(&there, queue[3].id, None).unwrap();
    let ben_id = ana.app.computers()[1].id.clone();
    assert!(ana.app.files(&ben_id, "/made/up").unwrap_err().contains("Ben is offline"));
    drop(ana);
    let ana = open(root, "ana", &network); // They outlast a restart here.
    assert!(blocked(&ana).contains("was finished when Ben was last online"), "{}", blocked(&ana));
    assert_eq!(ana.queue(2, true), ["one", "2", "four"].map(|text| row(text, Some(Way::Here))));

    let ben = open(root, "ben", &network);
    until("ben has them", 10, || ana.queue(2, true) == ["one", "2", "four"].map(|text| row(text, Some(Way::There))));
    assert_eq!(ben.queue(2, false), ["one", "2", "four"].map(|text| row(text, None)), "once and in order");
    let first = ana.app.detail(&there).unwrap().queue;
    ana.app.move_followup(&there, first[2].id, Some(first[0].id)).unwrap();
    assert_eq!(ana.queue(2, true), ["four", "one", "2"].map(|text| row(text, Some(Way::There))));
    assert_eq!(
        ben.queue(2, false),
        ["four", "one", "2"].map(|text| row(text, None)),
        "its agent gets them in this order"
    );
    ana.app.move_followup(&there, first[2].id, None).unwrap();
    assert_eq!(ben.queue(2, false), ["one", "2", "four"].map(|text| row(text, None)));
    let mine = format!("session:{}", session(2));
    ben.app.remove_followup(&mine, ben.app.detail(&mine).unwrap().queue[0].id).unwrap();
    until("ana hears that ben removed one", 10, || {
        ana.queue(2, true)[0].2.as_deref() == Some("It was removed on that computer before its agent took it.")
    });
    ana.send(2, "five");
    until("ben has another one", 2, || ben.queue(2, false).len() == 3);
    let (folders, id) = (ben.folders.clone(), ben.app.computers()[1].id.clone());
    drop(ben);
    until("ben is offline again", 5, || ana.link() == Some(Link::Offline));
    ana.send(2, "to nobody");
    // Without anybody in his team, ben would not be on the network at all.
    let other = iroh::SecretKey::generate().public().to_string();
    agentmind::store::Store::open(&folders.graph()).unwrap().update_team(&[other], &[id]).unwrap();
    let ben = open(root, "ben", &network);
    until("ana hears that she was removed", 10, || ana.link() == Some(Link::Removed));
    assert!(blocked(&ana).contains("no longer knows this device"), "{}", blocked(&ana));
    until("nothing waits for ben any more", 10, || ana.queue(2, true).iter().all(|(.., failed)| failed.is_some()));
    assert!(ana.queue(2, true).last().unwrap().2.as_deref().unwrap().contains("needs a new invite"));
    // Taken back, she sends it again at once. What she knows of ben can still be from before.
    ana.app.join(&ben.app.invite().unwrap()).unwrap();
    ana.app.send_again(&there, ana.app.detail(&there).unwrap().queue.last().unwrap().id).unwrap();
    until("ben took it after he took ana back", 15, || ben.queue(2, false).last() == Some(&row("to nobody", None)));
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(5) {
        assert_eq!(ana.queue(2, true).last().unwrap().2, None, "ben has it, after {:?}", begun.elapsed());
        std::thread::sleep(Duration::from_millis(20));
    }
    ana.app.remove(&ana.app.computers()[1].id.clone()).unwrap();
    assert!(ana.queue(2, true).iter().all(|(.., failed)| failed.is_some()));
    assert!(ana.app.send(&there, "six", &Choice::default()).unwrap_err().contains("no longer in the team"));

    // Ben removes her as well. They connect again when both want it, and nothing from before goes out once more.
    let others = |one: &Computer| one.app.computers().into_iter().filter(|c| c.id != HERE).collect::<Vec<_>>();
    until("ben hears that he was removed", 10, || others(&ben).iter().any(|c| ben.app.link(&c.id) == Link::Removed));
    for one in [&ana, &ben] {
        others(one).iter().for_each(|c| one.app.remove(&c.id).unwrap()); // Also the made-up one, or they would have a team.
    }
    let before = (ana.queue(2, true), ben.queue(2, false));
    ana.app.join(&ben.app.invite().unwrap()).unwrap();
    until("they are one team again", 15, || [&ana, &ben].into_iter().all(|one| others(one).iter().any(|c| c.online)));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!((ana.queue(2, true), ben.queue(2, false)), before);
}
