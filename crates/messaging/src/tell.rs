//! One agent session gives another one work. It goes through the queue in which the follow-ups of a person wait, and says
//! that no person wrote it.

use crate::{Res, SCHEMA, insert, insert_to, signed, source, starts_again};
use agentmind::models::Choice;
use agentmind::secrets;
use agentmind::store::{Store, clip};
use crate::Agent;

/// In an hour, from one session. Two agents that answer each other would go on for ever.
const MOST: i64 = 10;

/// Queues `text` for the session `to`, here or on another computer of the team, and returns the title of that session. The
/// same rules hold as for what a person writes: it waits until the session is free. `teller` is the id of the session that
/// gives it, when its agent tells that to the commands it runs. The others count as one, and are named by their `folder`.
// shortcut: two of them at the same moment can both be the last one, count in the step that saves once that matters.
pub fn tell(store: &Store, teller: Option<&str>, folder: &str, to: &str, text: &str) -> Res<String> {
    let to = format!("session:{}", to.trim_start_matches("session:"));
    let (node, title, _) = store.about(&to)?.ok_or(UNKNOWN)?;
    let teller = teller.map(|id| store.about(&format!("session:{id}"))).transpose()?.flatten().filter(|(id, ..)| !id.starts_with("session:@"));
    let (id, name) = match teller {
        Some((id, title, _)) => (id.clone(), format!("{} ({id})", clip(&title, 100))),
        None => (String::new(), format!("an agent session in {folder}")),
    };
    if id == node {
        return Err("This is the session itself.".into());
    }
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT count(*) FROM follow_up WHERE told = ?1 AND again IS NULL AND at > unixepoch() - 3600";
    if store.conn.query_row(sql, [&id], |r| r.get::<_, i64>(0))? >= MOST {
        return Err(format!("This session has told others something {MOST} times in the last hour, so nothing was sent. Leave the rest to the person.").into());
    }
    let name = format!("{name} on {}", store.my_name()?.as_deref().unwrap_or("this computer"));
    let text = signed("Follow-up", &name, secrets::clean(text).as_ref())?;
    let bare = node.trim_start_matches("session:");
    if let Some((computer, name, _)) = store.owner(&node)? {
        if store.apart(&computer)?.is_some() {
            return Err(format!("This computer is not connected to {name} any more.").into());
        }
        insert_to(store, bare, &text, &Choice::default(), Some(&id))?;
    } else if source(store, bare)?.is_some_and(|(path, _)| matches!(Agent::of_source(&path), Agent::Claude | Agent::Codex) || starts_again(store, bare).unwrap_or(false)) {
        insert(store, bare, &text, None, Some(&id), &Choice::default())?;
    } else {
        return Err("The agent of that session takes no messages.".into());
    }
    Ok(title)
}

/// What an agent that names a wrong session gets to read.
pub const UNKNOWN: &str = "AgentMind does not know this session. Name it by its id, such as session:1b2c…";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{awaited, claude_next, from_teammates, queued, remove, reword, send_again, send_now, set_status};
    use agentmind::store::put_node;
    use agentmind::turns::{self, Why};
    use std::path::Path;

    #[test]
    fn a_session_gives_another_one_work_as_itself() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        store.update_team(&["ben".into()], &[]).unwrap();
        let tx = store.conn.transaction().unwrap();
        for (id, title) in [("a", "Say \"hi\""), ("b", "Fix the cart"), ("k", "Kiro"), ("@1/t", "Theirs")] {
            put_node(&tx, &format!("session:{id}"), "session", title, "", "2026-01-01T00:00:00Z").unwrap();
        }
        tx.commit().unwrap();
        for (path, id) in [("/x/a.jsonl", "a"), ("/x/b.jsonl", "b"), ("/x/.kiro/sessions/cli/k.jsonl", "k")] {
            store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)", [path, id]).unwrap();
        }
        turns::stops(&store.conn, "b", Why::Stopped).unwrap();
        let mut last = from_teammates(&store).unwrap();

        let tell = |to: &str, text: &str| tell(&store, Some("a"), "shop", to, text);
        assert_eq!(tell("session:b", "Round once, password=zebrafish1").unwrap(), "Fix the cart");
        assert_ne!(std::mem::replace(&mut last, from_teammates(&store).unwrap()), from_teammates(&store).unwrap(), "the window looks again");
        let one = queued(&store, "b").unwrap().remove(0);
        assert_eq!(one.from(), Some(("Say 'hi' (session:a) on this computer", "Round once, password=[secret removed: password]")));
        assert!(one.text.starts_with("Sent through AgentMind, not typed by this computer's user. "), "{}", one.text);
        assert!(claude_next(&store, "b", false).unwrap().is_none(), "only the person ends a pause");
        assert!(send_now(&store, "b", one.id).is_err(), "it never goes into a running turn");
        assert!(reword(&store, "b", one.id, &one.text, "mine now", false).is_err());
        turns::go_on(&store.conn, "b").unwrap();
        let next = claude_next(&store, "b", false).unwrap().unwrap();
        assert!(next.contains(r#""asUser":false"#), "{next}");
        set_status(&store, "b", one.id, "failed: no answer").unwrap();
        let again = send_again(&store, "b", one.id).unwrap();
        assert!(queued(&store, "b").unwrap().iter().any(|q| q.id == again && q.theirs));
        remove(&store, "b", again).unwrap();

        // For another computer it goes the way of all follow-ups.
        tell("t", "Look at this").unwrap();
        assert_eq!(awaited(&store).unwrap(), ["ben"]);
        assert!(queued(&store, "@1/t").unwrap()[0].theirs);

        for (to, text, why) in [("a", "x", "itself"), ("gone", "x", "does not know"), ("k", "x", "takes no messages"), ("b", " ", "Write something")] {
            assert!(tell(to, text).unwrap_err().to_string().contains(why), "{to}");
        }
        while queued(&store, "b").unwrap().len() < 9 {
            tell("b", "And this").unwrap();
        }
        assert!(tell("b", "And this").unwrap_err().to_string().contains("10 times"));
        super::tell(&store, Some("unknown"), "shop", "b", "From somebody else").unwrap();
        assert!(queued(&store, "b").unwrap().last().unwrap().from().unwrap().0.starts_with("an agent session in shop on "));
    }
}
