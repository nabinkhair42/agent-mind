//! Sessions that ran out of credit in the middle of their work go on by themselves when they have some again, when the
//! person wants that.

use super::cut_off::continues;
use super::delivery::change;
use super::silent::{CONTINUE, QUIET, give_up};
use super::{Res, SCHEMA, What, note};
use agentmind::store::Store;
use agentmind::turns;
use std::collections::BTreeMap;

/// So often a session gets words before the person hears that it does not answer.
const TRIES: i64 = 3;

/// Returns when the others get theirs, in seconds since 1970. `since` is when the person asked for this: what ended
/// before that is not begun again. That an agent took the words does not say that it works, so without an answer they
/// go again, unless `works` knows that the session is at it or waits for the person.
pub fn go_on_after_reset(store: &Store, since: i64, works: impl Fn(&str) -> bool) -> Res<BTreeMap<String, i64>> {
    // A time that was over when the agent stopped would bring the same answer again and again. After a day the person has
    // moved on.
    // An answer takes the row's `why` away.
    let sql = "SELECT t.session, t.until, t.until + 60 < unixepoch(), coalesce(t.go_on, 0) > unixepoch(t.paused), count(f.id),
                 coalesce(max(f.claimed_at), 0) + ?2, coalesce(max(f.claimed_at), 0) + ?2 < unixepoch(),
                 EXISTS (SELECT 1 FROM follow_up w WHERE w.session = t.session AND w.computer IS NULL AND (w.status IN ('waiting', 'sending', 'given') OR w.status LIKE 'failed%'))
               FROM turn t JOIN node n ON n.id = 'session:' || t.session AND n.kind = 'session'
                 LEFT JOIN follow_up f ON f.session = t.session AND f.computer IS NULL AND f.claimed_at > unixepoch(t.paused)
               WHERE t.why = 'credit' AND t.until > unixepoch(t.paused) AND t.until > max(?1, unixepoch() - 86400) GROUP BY t.session";
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(sql)?;
    let rows = stmt
        .query_map([since, QUIET], |r| {
            Ok(Stopped {
                session: r.get(0)?,
                until: r.get(1)?,
                over: r.get(2)?,
                let_go: r.get(3)?,
                tries: r.get(4)?,
                again: r.get(5)?,
                quiet: r.get(6)?,
                queued: r.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut later = BTreeMap::new();
    for one in rows {
        if !store.stands(&format!("session:{}", one.session))? {
            continue;
        }
        if one.tries == 0 {
            match (one.let_go, one.over) {
                (true, _) => {} // The person took the words out.
                (false, false) => drop(later.insert(one.session, one.until)),
                // Claude Code goes on by itself in a terminal, a little earlier, and may still think about its first words.
                (false, true) if works(&one.session) => {}
                (false, true) => send(store, &one.session)?,
            }
        } else if one.queued {
            // It goes first, or the person sees why it failed.
        } else if !one.quiet {
            later.insert(one.session, one.again);
        } else if !works(&one.session) {
            again(store, &one.session, one.tries >= TRIES)?;
        }
    }
    Ok(later)
}

struct Stopped {
    session: String,
    until: i64,
    over: bool,
    let_go: bool,
    tries: i64,
    /// Until when it may take its time for the last one of them, and whether that is over.
    again: i64,
    quiet: bool,
    queued: bool,
}

fn again(store: &Store, session: &str, enough: bool) -> Res<()> {
    if enough {
        return give_up(store, session, CONTINUE, "Its limit is over. ", None);
    }
    change(store, session, |db| continues(db, session))
}

fn send(store: &Store, session: &str) -> Res<()> {
    change(store, session, |db| {
        // Nothing when the person was quicker, or their words were.
        let sql = "SELECT EXISTS (SELECT 1 FROM turn t
                   WHERE session = ?1 AND why = 'credit' AND coalesce(go_on, 0) <= unixepoch(paused) AND NOT EXISTS (SELECT 1 FROM follow_up f
                     WHERE f.session = t.session AND (f.status IN ('waiting', 'sending', 'given') OR f.claimed_at > unixepoch(t.paused))))";
        if db.query_row(sql, [session], |r| r.get(0))? {
            continues(db, session)?;
            note(db, session, What::Reset, "");
        }
        // So it happens once for each time that the credit ran out, also when the person removes it.
        turns::go_on(db, session)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{enqueue, queued, remove};
    use agentmind::turns::{Pause, Why, paused};

    #[test]
    fn a_session_goes_on_once_after_its_credit_is_back() {
        let dir = std::env::temp_dir().join(format!("agentmind-resets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("graph.db")).unwrap();
        store.conn.execute_batch(SCHEMA).unwrap();
        let now: i64 = store.conn.query_row("SELECT unixepoch()", [], |r| r.get(0)).unwrap();
        let stops = |session: &str, why: &str, until: Option<i64>| {
            store.conn.execute("INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', ?1, '', ''), ('message:' || ?1, 'message', 'user', 'Do it', '2026-01-02T03:04:05.000Z')", [session]).unwrap();
            store.conn.execute("INSERT OR IGNORE INTO edge(src, rel, dst, at) VALUES ('message:' || ?1, 'said_in', 'session:' || ?1, '2026-01-02T03:04:05.000Z')", [session]).unwrap();
            let sql = "INSERT OR REPLACE INTO turn(session, paused, why, until) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 hours'), ?2, ?3)";
            store.conn.execute(sql, (session, why, until.map(|until| now + until))).unwrap();
        };
        let texts = |session: &str| {
            queued(&store, session)
                .unwrap()
                .into_iter()
                .filter(|f| f.status != "sent")
                .map(|f| f.text)
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
        };
        stops("back", "credit", Some(-90));
        stops("later", "credit", Some(3000));
        stops("unknown", "credit", None);
        stops("stopped", "stopped", Some(-90));
        stops("broke", "error", Some(-90));
        stops("again and again", "credit", Some(-3 * 3600));
        stops("archived", "credit", Some(-90));
        stops("queue", "credit", Some(-90));
        stops("written", "credit", Some(-90));
        enqueue(&store, "queue", "my own words").unwrap();
        enqueue(&store, "written", "sent already").unwrap();
        store
            .conn
            .execute("UPDATE follow_up SET status = 'sent', claimed_at = unixepoch() WHERE session = 'written'", [])
            .unwrap();
        let archived = r#"{"here":[{"session":"archived","marked":{"Archived":5},"at":1}]}"#;
        store.set_meta(agentmind::store::MARKS, archived).unwrap();

        assert_eq!(
            go_on_after_reset(&store, now, |_| false).unwrap(),
            [("later".into(), now + 3000)].into(),
            "only what comes after the person asked for it"
        );
        assert!(texts("back").is_empty());
        go_on_after_reset(&store, now - 3600, |session| session == "back").unwrap();
        assert!(texts("back").is_empty(), "Claude Code was quicker");
        go_on_after_reset(&store, now - 3600, |_| false).unwrap();
        assert_eq!(texts("back"), [CONTINUE]);
        assert!(paused(&store.conn).unwrap().get("later").is_some_and(|Pause { why, .. }| *why == Why::Credit));
        for other in ["later", "unknown", "stopped", "broke", "again and again", "archived", "written"] {
            assert!(texts(other).is_empty(), "{other}");
        }
        assert_eq!(texts("queue"), ["my own words"]);
        remove(&store, "back", queued(&store, "back").unwrap()[0].id).unwrap();
        go_on_after_reset(&store, now - 3600, |_| false).unwrap();
        assert!(texts("back").is_empty());
        stops("back", "credit", Some(-90));
        go_on_after_reset(&store, now - 3600, |_| false).unwrap();
        assert_eq!(texts("back"), [CONTINUE]);
        stops("theirs", "credit", Some(-90));
        let task = agentmind::team::signed("Task", "Other (session:o), tell:1", "Do it").unwrap();
        store.conn.execute("UPDATE node SET body = ?1 WHERE id = 'message:theirs'", [task]).unwrap();
        go_on_after_reset(&store, now - 3600, |_| false).unwrap();
        let theirs = agentmind::team::signed("Follow-up", "Other (session:o)", CONTINUE).unwrap();
        assert_eq!(texts("theirs"), [theirs], "the work of another session goes on as theirs");
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn words_without_an_answer_go_again_and_then_the_person_hears_of_it() {
        let dir = std::env::temp_dir().join(format!("agentmind-silent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("graph.db")).unwrap();
        store.conn.execute_batch(SCHEMA).unwrap();
        let does = |sql: &str| store.conn.execute(sql, []).unwrap();
        does("INSERT INTO node(id, kind, label, body, at) VALUES ('session:a', 'session', 'a', '', '')");
        does(
            "INSERT INTO turn(session, paused, why, until) VALUES ('a', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 hours'), 'credit', unixepoch() - 3600)",
        );
        let now: i64 = store.conn.query_row("SELECT unixepoch()", [], |r| r.get(0)).unwrap();
        let look = |works: bool| go_on_after_reset(&store, now - 7200, |_| works).unwrap();
        let count = |status: &str| {
            let sql = "SELECT count(*) FROM follow_up WHERE status LIKE ?1";
            store.conn.query_row(sql, [status], |r| r.get::<_, i64>(0)).unwrap()
        };
        enqueue(&store, "a", "my own words").unwrap();
        for sent in 1..=TRIES {
            assert_eq!((look(false).len(), count("waiting")), (0, 1), "try {sent}");
            does("UPDATE follow_up SET status = 'sent', claimed_at = unixepoch() WHERE status = 'waiting'");
            assert!(look(false)["a"] >= now + QUIET, "it may take its time");
            assert_eq!(count("waiting"), 0);
            does("UPDATE follow_up SET claimed_at = claimed_at - 400");
            assert_eq!((look(true).len(), count("waiting")), (0, 0), "it works");
            look(false);
        }
        assert_eq!((count("waiting"), count("failed: Its limit%")), (0, 1));
        assert_eq!((look(false).len(), count("%")), (0, TRIES + 1), "and that is all");
        let answers = "INSERT INTO node(id, kind, label, body, at) VALUES ('message:1', 'message', 'assistant', 'Done', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+1 minute'));
                       INSERT INTO edge(src, rel, dst, at) SELECT id, 'said_in', 'session:a', at FROM node WHERE id = 'message:1'";
        store.conn.execute_batch(answers).unwrap();
        crate::tell_silent(&store, true, |_| crate::Does::Rests).unwrap();
        assert_eq!((count("failed%"), count("%")), (0, TRIES), "a late answer takes the row away");
        // An answer ends it, see `Turn::answers`.
        does("DELETE FROM follow_up WHERE status <> 'sent'");
        does("UPDATE turn SET why = NULL, until = NULL, paused = NULL");
        look(false);
        assert_eq!(count("%"), TRIES);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }
}
