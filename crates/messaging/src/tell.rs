//! One agent session gives another one work or news. It goes into the turn that runs there, or else stands first in the
//! queue in which the follow-ups of a person wait, and says that no person wrote it.

use crate::Agent;
use crate::free::{KEPT, is_free};
use crate::queue::{NUMBER, agents_first};
use crate::{Homes, Res, SCHEMA, change, in_shell, insert, insert_to, signed, source, starts_again};
use agentmind::models::Choice;
use agentmind::secrets;
use agentmind::store::{Store, TELL, clip};
use agentmind::team::BY_AGENT;

/// In an hour, from one session. Two agents that answer each other would go on for ever.
const MOST: i64 = 10;

/// `to` is an id or a name. Returns the number of this piece of work, by which `Store::read` says how far it is, and
/// the id of the session. `teller` is the session that gives it, when its agent tells that to the commands it runs: the
/// others count as one, and are named by their `folder`. With `back` it hears by itself what came of it, unless nobody
/// knows which session it is, or only its person can write to it.
// shortcut: two of them at the same moment can both be the last one, count in the step that saves once that matters.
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
    let teller = teller
        .map(|id| store.about(&format!("session:{id}")))
        .transpose()?
        .flatten()
        .filter(|(id, ..)| !id.starts_with("session:@"));
    let (id, name) = match teller {
        Some((id, title, project)) => {
            (id.clone(), format!("{} ({id}) in the project {}", clip(&title, 80), clip(&project, 60)))
        }
        None => (String::new(), format!("an agent session in {folder}")),
    };
    store.conn.execute_batch(SCHEMA)?;
    // What came from another device has no id of a session here either.
    let sql = "SELECT count(*) FROM follow_up WHERE told = ?1 AND sender IS NULL AND again IS NULL AND at > unixepoch() - 3600";
    if store.conn.query_row(sql, [&id], |r| r.get::<_, i64>(0))? >= MOST {
        return Err(format!("Limit reached: this session told others something {MOST} times in the last hour. Nothing was sent. Leave the rest to your person.").into());
    }
    let name = format!("{name} on {}, {NUMBER}", store.my_name()?.as_deref().unwrap_or("this computer"));
    let text = signed("Follow-up", &name, secrets::clean(text).as_ref())? + BY_AGENT;
    let bare = node.trim_start_matches("session:");
    if let Some((computer, name, _)) = store.owner(&node)? {
        if store.apart(&computer)?.is_some() {
            return Err(format!("This computer is not connected to {name} any more. Nothing was sent.").into());
        }
        let number = insert_to(store, bare, &text, &Choice::default(), Some(&id))?;
        return hears(store, homes, &id, number, back).map(|()| (number, node));
    }
    let agent = source(store, bare)?.map(|(path, _)| Agent::of_source(&path));
    let Some(agent) = agent
        .filter(|agent| matches!(agent, Agent::Claude | Agent::Codex) || starts_again(store, bare).unwrap_or(false))
    else {
        return Err("It cannot take work: its agent takes no messages. Nothing was sent.".into());
    };
    if is_free(store, homes, agent, bare)? {
        return Err(format!("Refused: {KEPT} Nothing was sent. Ask your person to write there.").into());
    }
    let number = insert(store, bare, &text, None, Some(&id), &Choice::default())?;
    hears(store, homes, &id, number, back).map(|()| (number, node))
}

fn hears(store: &Store, homes: &Homes, teller: &str, number: i64, back: bool) -> Res<()> {
    let bare = teller.trim_start_matches("session:");
    let Some((path, _)) = source(store, bare)?.filter(|_| back) else { return Ok(()) };
    if !is_free(store, homes, Agent::of_source(&path), bare)? {
        store.conn.execute("UPDATE follow_up SET back = 1 WHERE id = ?1", [number])?;
    }
    Ok(())
}

pub(crate) fn report(store: &Store) -> Res<()> {
    for one in store.reports(&in_shell())? {
        // `check` refuses it, and then nobody hears anything any more.
        let says = secrets::clean(&one.says).replace('\0', "");
        let text = signed("Follow-up", &one.from, &says)? + BY_AGENT;
        change(store, &one.to, |db| {
            if db.execute("UPDATE follow_up SET back = NULL WHERE id = ?1 AND back = 1", [one.number])? > 0 {
                let sql = "INSERT INTO follow_up(session, text, told, at) VALUES (?1, ?2, ?3, unixepoch())";
                db.execute(sql, [&one.to, &text, &format!("{TELL}{}", one.number)])?;
                agents_first(db, &one.to, db.last_insert_rowid())?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
