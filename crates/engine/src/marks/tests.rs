use super::*;
use agentmind::team::Peer;
use agentmind_sync::Link;
use std::path::PathBuf;
use std::time::Duration;

fn near(id: &str, link: Link, marks: &Marks) -> Near {
    let peer = Peer { id: id.into(), name: id.into(), synced_at: String::new() };
    Near { peer, link, live: sync::Live { marks: marks.of_here(), version: "0.9.0".into(), ..Default::default() } }
}

fn nowhere() -> PathBuf {
    std::env::temp_dir().join("agentmind-session-marks-none")
}

fn opened() -> Marks {
    let marks = Marks::default();
    marks.load(&Store::open(Path::new(":memory:")).unwrap(), &nowhere());
    marks
}

/// What Ben shows of the session `s` of Ana, as its name and whether it is archived.
fn shown(ben: &Marks) -> (Option<String>, bool) {
    let said = ben.said(&BTreeMap::from([("ana".into(), 1)])).unwrap();
    (said.names.get("session:@1/s").cloned(), said.archived.contains_key("session:@1/s"))
}

/// Ben tells Ana what waits, and hears what she has then.
fn meet(ana: &Marks, ben: &Marks) {
    let online = [near("ana", Link::Online, ana)];
    ben.hear(&online);
    for one in ben.to_tell(&online) {
        let at = ana.take(one.mark.clone());
        ben.told(&one, Ok(at));
    }
    ben.hear(&[near("ana", Link::Online, ana)]);
}

fn later() {
    std::thread::sleep(Duration::from_millis(3));
}

#[test]
fn a_rename_on_both_sides_ends_with_the_later_one_also_after_a_device_was_offline() {
    let (ana, ben) = (opened(), opened());
    ben.set(Some("ana"), "s", Marked::Name(Some("Cart".into())));
    let offline = [near("ana", Link::Offline, &ana)];
    ben.hear(&offline);
    assert!(ben.to_tell(&offline).is_empty());
    assert_eq!(shown(&ben).0.as_deref(), Some("Cart"), "shown before Ana has it");

    later();
    ana.set(None, "s", Marked::Name(Some("Basket".into())));
    meet(&ana, &ben);
    assert_eq!(shown(&ben).0.as_deref(), Some("Basket"), "Ana's is later");
    assert!(held(&ben.all).kept.there.is_empty());

    later();
    ben.set(Some("ana"), "s", Marked::Name(None));
    meet(&ana, &ben);
    assert_eq!(shown(&ben).0, None);
    assert_eq!(ana.said(&BTreeMap::new()).unwrap().names.get("session:s"), None, "Ben's is later");
}

#[test]
fn an_archived_session_that_works_again_is_out_on_every_device() {
    let (ana, ben) = (opened(), opened());
    ben.set(Some("ana"), "s", Marked::Archived(Some(100)));
    meet(&ana, &ben);
    assert!(shown(&ben).1);
    ana.wake(|_| (100, false));
    meet(&ana, &ben);
    assert!(shown(&ben).1, "nothing happened since");
    ana.wake(|_| (101, false));
    meet(&ana, &ben);
    assert!(!shown(&ben).1);

    ana.set(None, "s", Marked::Archived(Some(200)));
    ana.wake(|_| (0, true));
    assert!(ana.said(&BTreeMap::new()).unwrap().archived.is_empty(), "it works");
}

#[test]
fn an_older_agentmind_keeps_its_own_and_a_removed_device_gets_nothing() {
    let ben = opened();
    ben.set(Some("cat"), "c", Marked::Project(Some("blog".into())));
    let peer = Peer { id: "cat".into(), name: "Cat".into(), synced_at: String::new() };
    let old = Near { peer, link: Link::Online, live: sync::Live { version: "0.8.9".into(), ..Default::default() } };
    ben.hear(std::slice::from_ref(&old));
    assert!(ben.to_tell(std::slice::from_ref(&old)).is_empty());
    let said = ben.said(&BTreeMap::from([("cat".into(), 2)])).unwrap();
    assert_eq!(said.projects["session:@2/c"], "blog", "it stays here until Cat is updated");

    ben.hear(&[near("ana", Link::Online, &opened())]);
    assert!(held(&ben.all).kept.there.is_empty(), "Cat was removed");
}

#[test]
fn what_the_window_kept_before_goes_to_the_device_with_the_session_once() {
    let dir = std::env::temp_dir().join(format!("agentmind-session-marks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let before =
        r#"{"names":{"session:a":"Mine","session:@1/b":"Theirs","session:@7/c":"Gone"},"archived":{"session:a":5}}"#;
    std::fs::write(dir.join("sessions.json"), before).unwrap();
    let store = Store::open(Path::new(":memory:")).unwrap();
    store.conn.execute("INSERT INTO computer(n, id) VALUES (1, 'ana')", []).unwrap();
    let ben = Marks::default();
    ben.load(&store, &dir);
    let said = ben.said(&BTreeMap::from([("ana".into(), 1)])).unwrap();
    assert_eq!(said.names.len(), 2, "not that of a device that is gone");
    assert_eq!((said.names["session:a"].as_str(), said.archived["session:a"]), ("Mine", 5));
    assert!(ben.save(&store));

    // Ana named it herself already, which counts.
    let ana = opened();
    ana.set(None, "b", Marked::Name(Some("Hers".into())));
    let online = [near("ana", Link::Online, &ana)];
    for one in ben.to_tell(&online) {
        assert_eq!(one.mark.session, "b");
        ben.told(&one, Ok(ana.take(one.mark.clone())));
    }
    ben.hear(&[near("ana", Link::Online, &ana)]);
    assert_eq!(ben.said(&BTreeMap::from([("ana".into(), 1)])).unwrap().names["session:@1/b"], "Hers");

    let again = Marks::default();
    std::fs::write(dir.join("sessions.json"), r#"{"names":{"session:a":"Older"}}"#).unwrap();
    again.load(&store, &dir);
    assert_eq!(again.said(&BTreeMap::new()).unwrap().names["session:a"], "Mine", "taken over once");
    std::fs::remove_dir_all(dir).unwrap();
}
