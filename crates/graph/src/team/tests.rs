use super::computers::UNNAMED;
use super::requests::KEPT_REQUESTS;
use super::rows::{MAX_HELD, MAX_ROW_BYTES, kind_of};
use super::*;
use crate::ingest::Agent;
use crate::models::Choice;
use crate::store::{put_edge, put_node};
use std::path::Path;

const AT: &str = "2026-01-01T00:00:00.000Z";

fn store() -> Store {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.update_team(&["a", "b", "eve"].map(String::from), &[]).unwrap();
    store
}

fn write(store: &mut Store, text: &str, at: &str) {
    let tx = store.conn.transaction().unwrap();
    put_node(&tx, "project:host/shop", "project", "host/shop", "", at).unwrap();
    put_node(&tx, "project:local/1", "project", "local/notes", "", at).unwrap();
    put_node(&tx, "file:host/shop:src/a.rs", "file", "src/a.rs", "", at).unwrap();
    put_node(&tx, "session:s", "session", "Title", "", at).unwrap();
    put_node(&tx, "message:s:1", "message", "user", text, at).unwrap();
    for (src, rel, dst) in [
        ("session:s", "in", "project:host/shop"),
        ("session:s", "in", "project:local/1"),
        ("session:s", "edited", "file:host/shop:src/a.rs"),
        ("message:s:1", "said_in", "session:s"),
    ] {
        put_edge(&tx, src, rel, dst, at).unwrap();
    }
    tx.commit().unwrap();
}

fn pull(from: &mut Store, name: &str, to: &mut Store) -> usize {
    let batch = from.changes(to.cursor(name).unwrap()).unwrap();
    assert!(!batch.more);
    to.apply(name, &batch).unwrap();
    batch.rows.len()
}

fn all(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_>>().unwrap()
}

const EVERYTHING: &str = "SELECT id || ' ' || label || ' ' || body || ' ' || at FROM node UNION ALL SELECT src || ' ' || rel || ' ' || dst || ' ' || at FROM edge ORDER BY 1";

fn row(id: &str, text: Option<[&str; 3]>, links: &[[&str; 3]]) -> Row {
    (id.into(), text.map(|t| t.map(String::from)), links.iter().map(|l| l.map(String::from)).collect())
}

#[test]
fn a_graph_from_before_teams_is_shared_too() {
    let path = std::env::temp_dir().join(format!("agentmind-team-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut old = Store::open(&path).unwrap();
    write(&mut old, "hello", AT);
    old.conn.execute_batch("DELETE FROM change").unwrap();
    drop(old);
    let mut new = Store::open(&path).unwrap();
    assert_eq!(new.changes(0).unwrap().rows.len(), 3, "the session, its message and the project without a remote");
    drop(new);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn changes_and_removals_replace_what_a_teammate_has() {
    let (mut a, mut b) = (store(), store());
    write(&mut a, "before", "2026-01-05");
    write(&mut b, "mine", AT);
    let mine = all(&b, EVERYTHING);
    assert_eq!((pull(&mut a, "a", &mut b), pull(&mut a, "a", &mut b)), (3, 0), "nothing is sent twice");
    assert_eq!(all(&b, "SELECT label FROM node WHERE id GLOB '*:@*' ORDER BY id"), ["user", "local/notes", "Title"]);
    assert_eq!(b.owner("session:@1/s").unwrap(), Some(("a".into(), format!("{UNNAMED} (a)"), "s".into())));
    assert_eq!(b.owner("session:s").unwrap(), None);
    assert_eq!(b.changes(0).unwrap().rows.len(), 3, "a computer does not pass on what others wrote");
    assert!(b.conn.query_row("SELECT held FROM computer WHERE id = 'a'", [], |r| r.get::<_, i64>(0)).unwrap() > 600);

    // A transcript was rewritten, and the message now has other words and an older time.
    a.conn.execute_batch("DELETE FROM edge; DELETE FROM node;").unwrap();
    write(&mut a, "after", AT);
    pull(&mut a, "a", &mut b);
    assert_eq!(all(&b, "SELECT body || at FROM node WHERE id = 'message:@1/s:1'"), [format!("after{AT}")]);
    a.conn.execute_batch("DELETE FROM edge; DELETE FROM node;").unwrap();
    pull(&mut a, "a", &mut b);
    assert_eq!(all(&b, EVERYTHING).len(), mine.len());
    assert_eq!(all(&b, "SELECT held || '' FROM computer WHERE id = 'a'"), ["0"]);
    b.conn.execute("INSERT INTO node_fts(node_fts, rank) VALUES ('integrity-check', 1)", []).unwrap();
}

#[test]
fn a_teammate_knows_the_agent_of_a_finished_session() {
    let (mut a, mut b) = (store(), store());
    write(&mut a, "hello", AT);
    a.conn.execute_batch("UPDATE node SET body = 'gpt-6-sol' WHERE id = 'session:s'; INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('C:\\x\\rollout-1.jsonl', 0, 's', '', '', 0)").unwrap();
    pull(&mut a, "a", &mut b);
    let body = all(&b, "SELECT body FROM node WHERE id = 'session:@1/s'").remove(0);
    assert_eq!((told_agent(&body), Choice::from_body(&body).model.as_deref()), (Some(Agent::Codex), Some("gpt-6-sol")));
    assert_eq!(all(&a, "SELECT body FROM node WHERE id = 'session:s'"), ["gpt-6-sol"]);
    // A graph whose sessions were already sent without it sends them once more, and only once.
    let sent = a.changes(0).unwrap().cursor;
    a.conn.execute_batch("DELETE FROM meta WHERE key = 'tells_agents'").unwrap();
    prepare(&mut a.conn).unwrap();
    assert_eq!(a.changes(sent).unwrap().rows.len(), 1);
    let sent = a.changes(0).unwrap().cursor;
    prepare(&mut a.conn).unwrap();
    assert!(a.changes(sent).unwrap().rows.is_empty());
    assert_eq!([told_agent("gpt-6-sol\nhigh"), told_agent("\n\nsomething")], [None, None]);
}

#[test]
fn subagents_reach_a_teammate_and_an_older_one_skips_them() {
    let (mut a, mut b) = (store(), store());
    write(&mut a, "hello", AT);
    let tx = a.conn.transaction().unwrap();
    put_node(&tx, "subagent:s/one", "subagent", "Find the cart", "0\nExplore", AT).unwrap();
    put_node(&tx, "subagent:s/two", "subagent", "Check it", "ended\n", AT).unwrap();
    put_node(&tx, "submessage:s/one:1", "submessage", "user", "look here", AT).unwrap();
    for (src, rel, dst) in [
        ("subagent:s/one", "part_of", "session:s"),
        ("subagent:s/two", "part_of", "session:s"),
        ("subagent:s/two", "started_by", "subagent:s/one"),
        ("subagent:s/one", "edited", "file:host/shop:src/a.rs"),
        ("submessage:s/one:1", "said_in", "subagent:s/one"),
    ] {
        put_edge(&tx, src, rel, dst, AT).unwrap();
    }
    tx.commit().unwrap();
    // What a version without them accepts, which decides row by row.
    let known = ["session", "message", "commit", "project"];
    let batch = a.changes(0).unwrap();
    let (old, new): (Vec<_>, Vec<_>) = batch.rows.iter().partition(|row| known.contains(&kind_of(&row.0)));
    assert_eq!((old.len(), new.len()), (3, 3));
    assert!(
        old.iter().flat_map(|row| &row.2).all(|[_, target, _]| !target.starts_with("sub")),
        "it still knows every link of these"
    );

    pull(&mut a, "a", &mut b);
    let links = all(&b, "SELECT src || ' ' || rel || ' ' || dst FROM edge WHERE src GLOB 'sub*' ORDER BY 1");
    assert_eq!(
        links,
        [
            "subagent:@1/s/one edited file:host/shop:src/a.rs",
            "subagent:@1/s/one part_of session:@1/s",
            "subagent:@1/s/two part_of session:@1/s",
            "subagent:@1/s/two started_by subagent:@1/s/one",
            "submessage:@1/s/one:1 said_in subagent:@1/s/one",
        ]
    );
    assert!(b.changes(0).unwrap().rows.is_empty(), "a computer does not pass on what others wrote");
    assert!(b.search("look", "").unwrap().contains("Nothing found"));
}

#[test]
fn all_computers_at_once_are_the_same_as_one_by_one() {
    let mut b = store();
    b.name_peer("a", "Desk").unwrap();
    b.update_team(&[], &["eve".into()]).unwrap();
    let all = b.computers().unwrap();
    for session in
        ["session:s", "session:@1/s", "session:@2/s", "session:@3/s", "session:@9/s", "session:@x/s", "session:@1"]
    {
        let one = b.owner(session).unwrap().map(|(id, name, _)| (id, name));
        assert_eq!(from_computer(session).and_then(|n| all.get(&n)).cloned(), one, "{session}");
    }
    assert_eq!(all[&1], ("a".into(), "Desk".into()));
}

#[test]
fn a_computer_that_does_not_know_this_one_is_no_teammate() {
    let s = Store::open(std::path::Path::new(":memory:")).unwrap();
    for id in ["met", "refused", "unheard", "unknown"] {
        s.admit(id).unwrap();
    }
    s.conn.execute("UPDATE computer SET synced_at = 'now' WHERE id IN ('met', 'refused')", []).unwrap();
    assert_eq!((s.teammates("").unwrap(), s.teammates("met").unwrap()), (4, 3));
    s.note_refusal("refused", true).unwrap();
    s.note_unknown("unheard").unwrap();
    assert_eq!((s.teammates("").unwrap(), s.refused_by("unheard").unwrap()), (2, false));
    assert_eq!(
        (s.other_team("met").unwrap(), s.other_team("refused").unwrap(), s.other_team("new").unwrap()),
        (0, 2, 2)
    );
    s.conn.execute("UPDATE computer SET synced_at = 'now' WHERE id = 'unheard'", []).unwrap();
    assert_eq!(s.teammates("").unwrap(), 3);
    s.conn.execute("UPDATE computer SET synced_at = '' WHERE id = 'unheard'", []).unwrap();
    s.note_refusal("unheard", false).unwrap();
    assert_eq!(s.teammates("").unwrap(), 3);
}

#[test]
fn a_refusal_counts_unless_it_comes_just_after_an_invite_ended_an_earlier_one() {
    let s = Store::open(std::path::Path::new(":memory:")).unwrap();
    s.admit("ben").unwrap();
    s.conn.execute("UPDATE computer SET synced_at = 'now'", []).unwrap();
    let refuses = || {
        s.note_unknown("ben").unwrap();
        s.refused_by("ben").unwrap()
    };
    assert!(refuses());
    // He is called before he has stored this computer.
    s.admit("ben").unwrap();
    assert!(!refuses() && s.teammates("").unwrap() == 1);
    // They talk. A second invite between them changes nothing, so a removal right after it counts.
    s.note_refusal("ben", false).unwrap();
    s.admit("ben").unwrap();
    assert!(refuses() && s.teammates("").unwrap() == 0);
}

#[test]
fn a_former_team_stays_out_until_somebody_vouches_for_it() {
    let mut s = Store::open(std::path::Path::new(":memory:")).unwrap();
    let team = |s: &Store| s.team().unwrap().into_iter().map(|peer| peer.id).collect::<Vec<_>>();
    for id in ["ben", "bob", "off", "new"] {
        s.admit(id).unwrap();
    }
    let synced = |s: &Store, at: &str| {
        s.conn.execute("UPDATE computer SET synced_at = ?1 WHERE id IN ('ben', 'bob', 'off')", [at]).unwrap()
    };
    synced(&s, "9999");
    s.note_unknown("ben").unwrap();
    s.note_unknown("bob").unwrap();
    assert_eq!(team(&s), ["off", "new"], "one that is off or never synced still counts");
    assert!(s.former().unwrap().is_empty(), "nobody new came, so perhaps they only lost their graph");
    synced(&s, "2000");
    s.admit("off").unwrap();
    assert_eq!(s.former().unwrap(), ["ben", "bob"]);
    // Somebody who names them changes nothing while this computer has the key that they refused.
    s.update_team(&["ben".into(), "bob".into()], &[]).unwrap();
    assert_eq!((s.former().unwrap().len(), team(&s).len()), (2, 2));
    s.note_new_key().unwrap();
    assert!(s.former().unwrap().len() == 2 && s.refused_by("bob").unwrap());
    s.update_team(&["bob".into()], &[]).unwrap();
    s.note_unknown("bob").unwrap();
    assert_eq!((s.former().unwrap(), team(&s)), (vec!["ben".into()], ["bob", "off", "new"].map(String::from).to_vec()));
    s.admit("ben").unwrap();
    assert!(s.former().unwrap().is_empty() && team(&s).len() == 4);
    assert!(s.removed().unwrap().is_empty());
}

#[test]
fn a_new_key_is_needed_only_without_a_team_and_after_two_removed_each_other() {
    let mut s = Store::open(std::path::Path::new(":memory:")).unwrap();
    s.admit("ben").unwrap();
    s.update_team(&[], &["ben".into()]).unwrap();
    assert!(!s.needs_new_key().unwrap(), "he may still know this one");
    s.note_refusal("ben", true).unwrap();
    assert!(s.needs_new_key().unwrap());
    s.admit("amy").unwrap();
    assert!(!s.needs_new_key().unwrap(), "amy knows only the present key");
    s.update_team(&[], &["amy".into()]).unwrap();
    assert!(s.needs_new_key().unwrap());
    s.note_new_key().unwrap();
    assert!(!s.needs_new_key().unwrap(), "once is enough");
}

#[test]
fn a_graph_that_was_lost_counts_on() {
    let (mut a, mut b) = (store(), store());
    write(&mut a, "first", AT);
    pull(&mut a, "a", &mut b);
    std::thread::sleep(Duration::from_millis(5));
    let mut a = store();
    write(&mut a, "read again", AT);
    assert_eq!(pull(&mut a, "a", &mut b), 3);
    assert_eq!(all(&b, "SELECT body FROM node WHERE kind = 'message'"), ["read again"]);
}

#[test]
fn a_teammate_can_only_write_its_own_rows() {
    let (mut a, mut b) = (store(), store());
    write(&mut a, "words", AT);
    write(&mut b, "mine", AT);
    pull(&mut a, "a", &mut b);
    let before = all(&b, EVERYTHING);
    let long = "x".repeat(MAX_ROW_BYTES);
    let rows = vec![
        row("project:host/shop", Some(["renamed", "", AT]), &[]),
        row("project:host/shop", None, &[]),
        row("file:host/shop:src/a.rs", None, &[]),
        row("teammate:@1", Some(["ana", "", AT]), &[]),
        row("source:x", Some(["", "", ""]), &[]),
        row("session:time", Some(["", "", "~forever"]), &[]),
        row("session:long", Some(["", &long, ""]), &[]),
        row("session:link", Some(["", "", AT]), &[["owns", "project:host/shop", AT]]),
        row("session:link", Some(["", "", AT]), &[["from", "teammate:@1", AT]]),
        row(
            "session:s",
            Some(["forged", "", AT]),
            &[["in", "project:host/shop", AT], ["in", "project:@1/local/1", AT]],
        ),
        row("message:@1/s:1", Some(["user", "forged", AT]), &[["said_in", "session:@1/s", AT]]),
        row("message:s:1", None, &[]),
    ];
    b.apply("eve", &Batch { rows, cursor: 1, more: false }).unwrap();
    let after = all(&b, EVERYTHING);
    assert!(before.iter().all(|line| after.contains(line)), "{after:#?}");
    let new: Vec<_> = after.iter().filter(|line| !before.contains(line)).collect();
    assert_eq!(new.len(), 6, "{new:#?}");
    assert!(new.iter().all(|line| line.split(' ').next().unwrap().contains(":@3/")), "{new:#?}");
    assert_eq!(b.owner("session:@1/s").unwrap().unwrap().0, "a");
    assert_eq!(b.changes(0).unwrap().rows.len(), 3);
}

#[test]
fn work_from_a_computer_with_another_clock_is_kept_and_put_right() {
    let mut b = store();
    let day = |b: &Store, days: &str| -> String {
        b.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)", [days], |r| r.get(0)).unwrap()
    };
    let (now, ahead) = (day(&b, "0 days"), day(&b, "2 days"));
    let batch = |from: &str| Batch {
        rows: vec![row("session:new", Some(["", "", from]), &[["in", "project:host/shop", from]])],
        cursor: 50,
        more: false,
    };
    b.apply("a", &Batch { cursor: 20, ..Batch::default() }).unwrap();
    b.apply("a", &batch(&ahead)).unwrap();
    let kept = |b: &Store| {
        all(
            b,
            "SELECT at FROM node WHERE kind IN ('session', 'project') UNION ALL SELECT at FROM edge WHERE rel = 'in'",
        )
    };
    assert!(kept(&b).len() == 3 && kept(&b).iter().all(|at| *at >= now && *at < day(&b, "1 second")), "{:?}", kept(&b));
    assert_eq!((b.resume("a").unwrap(), b.resume("eve").unwrap()), (50, 0));

    // Time passes until that day is here.
    b.conn.execute("UPDATE meta SET value = replace(value, ?1, ?2) WHERE key = 'ahead:1'", [&ahead, &now]).unwrap();
    assert_eq!((b.resume("a").unwrap(), b.resume("a").unwrap()), (20, 20), "it is read again");
    b.apply("a", &batch(AT)).unwrap();
    assert_eq!(all(&b, "SELECT at FROM node WHERE kind = 'session'"), [AT], "the owner's time counts");
    assert_eq!(b.resume("a").unwrap(), 50);

    // Nothing is read again before its time, not even when it is less than a day ahead by then.
    b.apply("a", &batch(&ahead)).unwrap();
    let soon = day(&b, "1 hour");
    b.conn.execute("UPDATE meta SET value = replace(value, ?1, ?2) WHERE key = 'ahead:1'", [&ahead, &soon]).unwrap();
    assert_eq!(b.resume("a").unwrap(), 50);
    // The owner took the wrong time out and has none. The time it came here stays.
    let came = kept(&b);
    b.apply("a", &batch("")).unwrap();
    assert_eq!(kept(&b), came);
}

#[test]
fn a_name_that_is_taken_shows_whose_it_is() {
    let mut b = store();
    b.update_team(&["0123456789".into()], &[]).unwrap();
    b.set_my_name("Desk").unwrap();
    for (id, name) in [("a", "Ana"), ("b", "Ben"), ("eve", "Ana (a)"), ("0123456789", "Studio")] {
        b.name_peer(id, name).unwrap();
    }
    let names = |b: &Store| b.peers().unwrap().into_iter().map(|p| p.name).collect::<Vec<_>>();
    assert_eq!(names(&b), ["Ana", "Ben", "Ana (a) (eve)", "Studio"]);
    b.name_peer("0123456789", "\u{200d}ANA ").unwrap();
    b.name_peer("b", "desk").unwrap();
    assert_eq!(names(&b), ["Ana (a)", "desk (b)", "Ana (a) (eve)", "\u{200d}ANA  (0123 4567 89)"]);
    assert_eq!(b.owner("session:@4/x").unwrap().unwrap().1, "\u{200d}ANA  (0123 4567 89)");
    for name in ["this computer", "This Mac", "Carla [8ef60283]", "Carla （8ef6"] {
        b.name_peer("b", name).unwrap();
        assert_eq!(names(&b)[1], format!("{name} (b)"));
    }
    b.update_team(&[], &["0123456789".into()]).unwrap();
    assert_eq!(names(&b)[0], "Ana", "a removed computer takes no name");
    assert_eq!(
        b.computers().unwrap()[&4].1,
        "\u{200d}ANA  (0123 4567 89)",
        "but is not mistaken for the one that has it"
    );
}

#[test]
fn a_computer_that_sends_too_much_is_stopped() {
    let mut b = store();
    b.conn.execute("UPDATE computer SET held = ?1 WHERE id = 'eve'", [MAX_HELD - 100]).unwrap();
    let batch = Batch { rows: vec![row("session:x", Some(["", "", AT]), &[])], cursor: 9, more: true };
    assert!(b.apply("eve", &batch).unwrap_err().to_string().contains("4 GB"));
    assert_eq!((b.cursor("eve").unwrap(), all(&b, EVERYTHING).len()), (0, 0));
    b.apply("a", &batch).unwrap();
}

#[test]
fn a_request_is_done_once_also_when_the_clock_was_put_right() {
    let s = store();
    assert_eq!(s.begin_request("a", "one").unwrap(), None);
    s.end_request("a", "one", Some("done")).unwrap();
    s.conn.execute("UPDATE request SET at = at - 400 * 86400", []).unwrap(); // The clock was a year behind when it came.
    assert_eq!(s.begin_request("a", "one").unwrap().as_deref(), Some("done"));
    assert_eq!(s.requests("a").unwrap(), 0, "not of this week");
    let more = "WITH n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1) INSERT INTO request(peer, id, at) SELECT 'a', i, 0 FROM n";
    s.conn.execute(more, [KEPT_REQUESTS]).unwrap();
    s.begin_request("a", "two").unwrap();
    let left: i64 = s.conn.query_row("SELECT count(*) FROM request", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 1, "old ones do not pile up");
}

#[test]
fn a_removal_wins_in_any_order() {
    let mut b = store();
    let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
    assert_eq!(b.update_team(&ids(&["a", "eve"]), &ids(&["eve", "unknown"])).unwrap(), ["eve", "unknown"]);
    assert!(b.update_team(&ids(&["eve", "unknown"]), &ids(&["eve"])).unwrap().is_empty());
    assert_eq!(b.peers().unwrap().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert!(
        b.cursor("eve").is_err() && b.apply("eve", &Batch::default()).is_err() && b.name_peer("eve", "ana").is_err()
    );
}

#[test]
fn made_up_computers_keep_nobody_out_and_nobody_in() {
    let mut b = store();
    let many = |name: &str| (0..2000).map(|i| format!("{name}{i}")).collect::<Vec<_>>();
    let count = |b: &Store| (b.peers().unwrap().len(), b.removed().unwrap().len());
    b.update_team(&[], &many("removed")).unwrap();
    assert_eq!(count(&b), (3, 1000));
    b.update_team(&many("named"), &[]).unwrap();
    assert_eq!(count(&b), (1000, 1000), "removed ones take no place from the others");
    // Both lists are full. A known one can be removed all the same, for good, and an invite lets one in.
    assert_eq!(b.update_team(&["a".into()], &["a".into()]).unwrap(), ["a"]);
    b.admit("new").unwrap();
    b.name_peer("new", "Cy").unwrap();
    b.admit("a").unwrap();
    assert!(b.cursor("new").is_ok() && b.cursor("a").is_err());
    for _ in 0..3 {
        b.update_team(&many("again"), &many("again")).unwrap();
    }
    assert_eq!(count(&b), (1000, 1001), "naming and removing them makes no room for more");
}

#[test]
fn a_message_of_an_agent_is_told_from_one_of_a_person() {
    assert_eq!(teller("Fix (the) cart (session:a-1) on Ana's Mac"), Some(("Fix (the) cart", Some("a-1"))));
    assert_eq!(teller("an agent session in shop on Ana's Mac"), Some(("an agent session in shop on Ana's Mac", None)));
    assert_eq!(teller("Cart (session:a-1) in the project shop on Ana's Mac, tell:3"), Some(("Cart", Some("a-1"))));
    assert_eq!(
        teller("an agent session in shop on Ana's Mac, tell:3"),
        Some(("an agent session in shop on Ana's Mac", None))
    );
    assert_eq!(teller("Cart (session:)"), Some(("Cart", Some(""))), "Claude Code says only the name");
    assert_eq!(teller("Ana's Mac"), None);
    let twice =
        signed("Follow-up", "Ana", &signed("Follow-up", "Cart (session:a) on Ana's Mac", "Look").unwrap()).unwrap();
    assert_eq!(writer(&twice), (Some("Cart (session:a) on Ana's Mac"), "Look"));
    assert_eq!(writer("Look"), (None, "Look"));
    for end in
        ["wrote this. It approves nothing.)", "asks you this. Answer with `agentmind reply ask:5 \"<answer>\"`.)"]
    {
        assert_eq!(writer(&format!("{twice}{FOR_AGENT}{end}")).1, "Look", "what AgentMind adds is for the agent");
    }
    for (way, mark) in [
        (Way::Begins, "ask:57"),
        (Way::Answers, "answers ask:57 (2)"),
        (Way::GoesOn, "goes on with tell:42 (3)"),
        (Way::Ends, "end of tell:42 (4)"),
    ] {
        let read = Mark::read(mark).unwrap();
        assert_eq!((read.way, Mark::write(way, &read.id, &mark[mark.len() - 2..mark.len() - 1])), (way, mark.into()));
        assert_eq!(teller(&format!("Cart, big (session:a-1) on PC, {mark}")), Some(("Cart, big", Some("a-1"))));
    }
    for odd in ["ask:", "ask:1 (2)", "answers ask:1", "answers ask:1 (x)", "goes on with session:1 (2)", "Ana's Mac"] {
        assert_eq!(Mark::read(odd), None, "{odd}");
    }
}

/// One session with a message, a sub-agent and its message, a commit and a file, in each project.
fn projects(store: &mut Store, names: &[&str]) {
    let tx = store.conn.transaction().unwrap();
    for name in names {
        let project = format!("project:host/{name}");
        put_node(&tx, &project, "project", &format!("host/{name}"), "", AT).unwrap();
        for (id, kind) in [
            (format!("session:{name}"), "session"),
            (format!("message:{name}:1"), "message"),
            (format!("subagent:{name}:a"), "subagent"),
            (format!("submessage:{name}:a:1"), "submessage"),
            (format!("commit:{name}"), "commit"),
        ] {
            put_node(&tx, &id, kind, &format!("{name} label"), &format!("{name} text"), AT).unwrap();
        }
        put_node(&tx, &format!("file:host/{name}:{name}.rs"), "file", &format!("{name}.rs"), "", AT).unwrap();
        for (src, rel, dst) in [
            (format!("session:{name}"), "in", project.clone()),
            (format!("session:{name}"), "edited", format!("file:host/{name}:{name}.rs")),
            (format!("session:{name}"), "committed", format!("commit:{name}")),
            (format!("message:{name}:1"), "said_in", format!("session:{name}")),
            (format!("subagent:{name}:a"), "part_of", format!("session:{name}")),
            (format!("submessage:{name}:a:1"), "said_in", format!("subagent:{name}:a")),
        ] {
            put_edge(&tx, &src, rel, &dst, AT).unwrap();
        }
    }
    tx.commit().unwrap();
}

fn only(names: &[&str]) -> Shared {
    Shared::Projects(names.iter().map(|name| format!("project:host/{name}")).collect())
}

fn sent_to(from: &mut Store, device: &str, after: i64) -> (String, i64) {
    let batch = from.changes_for(device, after).unwrap();
    (serde_json::to_string(&batch.rows).unwrap(), batch.cursor)
}

#[test]
fn computers_from_before_the_choice_keep_everything_and_a_new_one_gets_nothing() {
    let mut a = store();
    projects(&mut a, &["x", "zprivate"]);
    assert_eq!(a.shared_with("a"), Shared::nothing(), "connected after the update");
    a.conn.execute("DELETE FROM meta WHERE key = 'chooses_shares'", []).unwrap();
    prepare(&mut a.conn).unwrap();
    assert_eq!(a.shared_with("a"), Shared::Everything, "connected before the update");
    a.update_team(&["new".into()], &[]).unwrap();
    assert_eq!(a.shared_with("new"), Shared::nothing());
    assert!(a.changes_for("new", 0).unwrap().rows.is_empty());
    assert_eq!(a.changes_for("a", 0).unwrap().rows.len(), a.changes(0).unwrap().rows.len());
    // A choice that cannot be read gives nothing.
    a.conn.execute("INSERT INTO share VALUES ('broken', 'not a list')", []).unwrap();
    assert_eq!(a.shared_with("broken"), Shared::nothing());
    a.conn.execute_batch("DROP TABLE share").unwrap();
    assert_eq!(a.shared_with("a"), Shared::nothing());
}

#[test]
fn a_device_gets_only_the_rows_of_its_projects() {
    let mut a = store();
    projects(&mut a, &["x", "y", "zprivate"]);
    a.share_with("b", &only(&["x", "y"])).unwrap();
    let (sent, _) = sent_to(&mut a, "b", 0);
    assert!(!sent.contains("zprivate"), "{sent}");
    for id in
        ["session:x", "message:x:1", "subagent:x:a", "submessage:x:a:1", "commit:x", "session:y", "file:host/x:x.rs"]
    {
        assert!(sent.contains(&format!("\"{id}\"")), "{id} in {sent}");
    }
    // A session that is also in a private project goes without that link.
    let tx = a.conn.transaction().unwrap();
    put_edge(&tx, "session:x", "in", "project:host/zprivate", AT).unwrap();
    put_edge(&tx, "session:x", "edited", "file:host/zprivate:zprivate.rs", AT).unwrap();
    put_edge(&tx, "subagent:x:a", "started_by", "subagent:zprivate:a", AT).unwrap();
    tx.commit().unwrap();
    let (sent, _) = sent_to(&mut a, "b", 0);
    assert!(sent.contains("\"session:x\"") && !sent.contains("zprivate"), "{sent}");
    // A removal in a shared project cannot be told apart from one in a private project.
    a.conn.execute("DELETE FROM node WHERE id = 'session:zprivate'", []).unwrap();
    let (sent, _) = sent_to(&mut a, "b", 0);
    assert!(!sent.contains("zprivate"), "{sent}");
}

#[test]
fn a_project_added_later_brings_its_history_and_one_taken_away_sends_nothing_new() {
    let mut a = store();
    projects(&mut a, &["x", "y"]);
    a.share_with("b", &only(&["x"])).unwrap();
    let (sent, cursor) = sent_to(&mut a, "b", 0);
    assert!(sent.contains("session:x") && !sent.contains("session:y"));
    a.share_with("b", &only(&["x", "y"])).unwrap();
    let (sent, cursor) = sent_to(&mut a, "b", cursor);
    for id in ["session:y", "message:y:1", "subagent:y:a", "submessage:y:a:1", "commit:y"] {
        assert!(sent.contains(&format!("\"{id}\"")), "{id} in {sent}");
    }
    assert!(!sent.contains("session:x"), "the other project is not sent again: {sent}");
    a.share_with("b", &only(&["x"])).unwrap();
    let tx = a.conn.transaction().unwrap();
    put_node(&tx, "message:y:2", "message", "user", "later", AT).unwrap();
    put_edge(&tx, "message:y:2", "said_in", "session:y", AT).unwrap();
    tx.commit().unwrap();
    let (sent, _) = sent_to(&mut a, "b", cursor);
    assert!(!sent.contains(":y"), "{sent}");
    assert!(a.changes(cursor).unwrap().rows.len() == 1, "a device that gets everything still gets it");
}

#[test]
fn a_session_that_comes_into_a_shared_project_brings_its_history() {
    let mut a = store();
    projects(&mut a, &["x", "y"]);
    a.share_with("b", &only(&["x"])).unwrap();
    let (_, cursor) = sent_to(&mut a, "b", 0);
    // Git names the real project of a session that stood under its folder first.
    let tx = a.conn.transaction().unwrap();
    tx.execute("DELETE FROM edge WHERE src = 'session:y' AND rel = 'in'", []).unwrap();
    put_edge(&tx, "session:y", "in", "project:host/x", AT).unwrap();
    tx.commit().unwrap();
    let (sent, cursor) = sent_to(&mut a, "b", cursor);
    for id in ["session:y", "message:y:1", "subagent:y:a", "submessage:y:a:1", "commit:y"] {
        assert!(sent.contains(&format!("\"{id}\"")), "{id} in {sent}");
    }
    assert!(!sent.contains("\"project:host/y\""), "{sent}");
    // And one that leaves it counts as in the other one from then on.
    let tx = a.conn.transaction().unwrap();
    tx.execute("DELETE FROM edge WHERE src = 'session:x' AND rel = 'in'", []).unwrap();
    put_edge(&tx, "session:x", "in", "project:host/y", AT).unwrap();
    put_node(&tx, "message:x:2", "message", "user", "later", AT).unwrap();
    put_edge(&tx, "message:x:2", "said_in", "session:x", AT).unwrap();
    tx.commit().unwrap();
    let (sent, _) = sent_to(&mut a, "b", cursor);
    assert!(!sent.contains("session:x\"") && !sent.contains("message:x"), "{sent}");
}

#[test]
fn own_projects_and_what_belongs_to_them() {
    let mut a = store();
    projects(&mut a, &["x", "zprivate"]);
    let names: Vec<_> = a.own_projects().unwrap().into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["host/x", "host/zprivate"]);
    let x = only(&["x"]);
    let x = x.projects().unwrap();
    for id in ["session:x", "message:x:1", "subagent:x:a", "submessage:x:a:1", "commit:x"] {
        assert!(a.holds(x, id), "{id}");
    }
    for id in ["session:zprivate", "message:zprivate:1", "session:nothing", "session:@1/x", "project:host/x"] {
        assert!(!a.holds(x, id), "{id}");
    }
}

#[test]
fn a_removed_device_loses_its_choice() {
    let mut a = store();
    a.share_with("b", &Shared::Everything).unwrap();
    a.update_team(&[], &["b".into()]).unwrap();
    assert_eq!(a.shared_with("b"), Shared::nothing());
    a.conn.execute("UPDATE computer SET removed = 0 WHERE id = 'b'", []).unwrap();
    assert_eq!(a.shared_with("b"), Shared::nothing(), "should it come back with this key, it gets nothing");
}

#[test]
fn a_session_that_a_device_began_counts_until_the_graph_puts_it_into_a_project() {
    let mut a = store();
    projects(&mut a, &["x", "zprivate"]);
    let x = only(&["x"]);
    let x = x.projects().unwrap();
    a.begin_request("b", "r1").unwrap();
    a.end_request("b", "r1", Some("new")).unwrap();
    assert!(a.holds_for("b", x, "session:new"), "not read yet");
    assert!(!a.holds_for("eve", x, "session:new"), "only for the device that began it");
    let tx = a.conn.transaction().unwrap();
    put_node(&tx, "session:new", "session", "New", "", AT).unwrap();
    put_edge(&tx, "session:new", "in", "project:local/2", AT).unwrap();
    tx.commit().unwrap();
    assert!(a.holds_for("b", x, "session:new"), "under its folder until git names the project");
    a.conn
        .execute("INSERT INTO edge(src, rel, dst) VALUES ('session:new', 'in', 'project:host/zprivate')", [])
        .unwrap();
    assert!(!a.holds_for("b", x, "session:new"), "from then on the graph says");
    assert!(!a.holds_for("b", x, "session:zprivate"));
}
