//! Sessions that ran out of credit in the middle of their work go on by themselves when they have some again, when the
//! person wants that.

use super::delivery::change;
use super::{Res, SCHEMA};
use agentmind::store::Store;
use agentmind::turns;
use std::collections::BTreeMap;

const WORDS: &str = "Continue";

/// Sends "Continue" to every session here whose time of new credit is over for a minute, and returns when the others get
/// theirs, by the agent's own id, in seconds since 1970. `since` is when the person asked for this: what ended before that
/// is not begun again. One whose follow-ups wait goes on with these instead.
pub fn go_on_after_reset(store: &Store, since: i64) -> Res<BTreeMap<String, i64>> {
    // A time that was over when the agent stopped would bring the same answer again and again. After a day the person has
    // moved on.
    let sql = "SELECT t.session, t.until, t.until + 60 < unixepoch() FROM turn t JOIN node n ON n.id = 'session:' || t.session AND n.kind = 'session'
               WHERE t.why = 'credit' AND coalesce(t.go_on, 0) <= unixepoch(t.paused) AND t.until > unixepoch(t.paused)
                 AND t.until > max(?1, unixepoch() - 86400)";
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(sql)?;
    let rows = stmt
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<(String, i64, bool)>, _>>()?;
    let mut later = BTreeMap::new();
    for (session, until, over) in rows {
        if !store.stands(&format!("session:{session}"))? {
            continue;
        }
        if over {
            send(store, &session)?;
        } else {
            later.insert(session, until);
        }
    }
    Ok(later)
}

fn send(store: &Store, session: &str) -> Res<()> {
    change(store, session, |db| {
        // Nothing when the person was quicker, or their words were.
        let sql = "INSERT INTO follow_up(session, text, at) SELECT session, ?2, unixepoch() FROM turn t
                   WHERE session = ?1 AND why = 'credit' AND coalesce(go_on, 0) <= unixepoch(paused) AND NOT EXISTS (SELECT 1 FROM follow_up f
                     WHERE f.session = t.session AND (f.status IN ('waiting', 'sending', 'given') OR f.claimed_at > unixepoch(t.paused)))";
        db.execute(sql, [session, WORDS])?;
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
        // It stopped two hours ago, and has credit again `until` seconds from now.
        let stops = |session: &str, why: &str, until: Option<i64>| {
            store.conn.execute("INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', ?1, '', '')", [session]).unwrap();
            let sql = "INSERT OR REPLACE INTO turn(session, paused, why, until) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 hours'), ?2, ?3)";
            store.conn.execute(sql, (session, why, until.map(|until| now + until))).unwrap();
        };
        let texts = |session: &str| {
            queued(&store, session)
                .unwrap()
                .into_iter()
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
        std::fs::write(dir.join("sessions.json"), r#"{"archived":{"session:archived":5}}"#).unwrap();

        assert_eq!(
            go_on_after_reset(&store, now).unwrap(),
            [("later".into(), now + 3000)].into(),
            "only what comes after the person asked for it"
        );
        assert!(texts("back").is_empty());
        go_on_after_reset(&store, now - 3600).unwrap();
        assert_eq!(texts("back"), [WORDS]);
        assert!(paused(&store.conn).unwrap().get("later").is_some_and(|Pause { why, .. }| *why == Why::Credit));
        for other in ["later", "unknown", "stopped", "broke", "again and again", "archived", "written"] {
            assert!(texts(other).is_empty(), "{other}");
        }
        assert_eq!(texts("queue"), ["my own words"]);
        // Taken out, it stays out until the credit runs out once more.
        remove(&store, "back", queued(&store, "back").unwrap()[0].id).unwrap();
        go_on_after_reset(&store, now - 3600).unwrap();
        assert!(texts("back").is_empty());
        stops("back", "credit", Some(-90));
        go_on_after_reset(&store, now - 3600).unwrap();
        assert_eq!(texts("back"), [WORDS]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
