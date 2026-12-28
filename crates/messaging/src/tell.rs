//! One agent session gives another one work or news. It goes into the turn that runs there, or else stands first in the
//! queue in which the follow-ups of a person wait, and says that no person wrote it.

use crate::exchange::{begin, frame, takes};
use crate::free::{KEPT, is_free};
use crate::queue::agents_first;
use crate::{Agent, Homes, Res, change, in_shell, signed, source};
use agentmind::secrets;
use agentmind::store::{Store, TELL};
use agentmind::team::Way;

/// `to` is an id or a name. Returns the number of this piece of work, by which `Store::read` says how far it is, and
/// the id of the session. `teller` is the session that gives it, when its agent tells that to the commands it runs, and
/// `folder` names it otherwise. With `back` it hears by itself what came of it, unless nobody knows which session it is,
/// or only its person can write to it.
pub fn tell(
    store: &Store,
    homes: &Homes,
    teller: Option<&str>,
    folder: &str,
    to: &str,
    text: &str,
    back: bool,
) -> Res<(i64, String)> {
    let node = store.meant(to, teller.unwrap_or_default())??;
    if let Some(why) = store.never_goes_on(&node)? {
        return Err(format!("It cannot take work: {why} Nothing was sent. Read it instead, or ask your person.").into());
    }
    if !takes(store, homes, &node)? {
        return Err(format!("Refused: {KEPT} Nothing was sent. Ask your person to write there.").into());
    }
    let (number, by) = begin(store, teller, folder, &node, TELL, text)?;
    hears(store, homes, &by, number, back).map(|()| (number, node))
}

fn hears(store: &Store, homes: &Homes, teller: &str, number: i64, back: bool) -> Res<()> {
    let bare = teller.trim_start_matches("session:");
    let Some((path, _)) = source(store, bare)? else { return Ok(()) };
    if !is_free(store, homes, Agent::of_source(&path), bare)? {
        store.conn.execute("UPDATE follow_up SET back = ?2 WHERE id = ?1", (number, back))?;
    }
    Ok(())
}

pub(crate) fn report(store: &Store) -> Res<()> {
    for one in store.reports(&in_shell())? {
        // `check` refuses it, and then nobody hears anything any more.
        let says = secrets::clean(&one.says).replace('\0', "");
        let text = signed("Follow-up", &one.from, &says)? + &frame(Way::Ends, None);
        change(store, &one.to, |db| {
            if db.execute("UPDATE follow_up SET back = NULL WHERE id = ?1 AND back = 1", [one.number])? > 0 {
                let sql = "INSERT INTO follow_up(session, text, told, thread, mark, at) VALUES (?1, ?2, ?3, ?3, ?4, unixepoch())";
                db.execute(sql, [&one.to, &text, &one.key, &one.mark])?;
                agents_first(db, &one.to, db.last_insert_rowid())?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
