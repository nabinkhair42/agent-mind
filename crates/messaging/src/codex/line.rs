//! AgentMind runs `codex app-server` itself for each task that it starts and each finished session that it goes on with
//! (ADR 0030). The program lives a little longer than the session works.

mod now;
mod session;

use super::commands::{Said, said};
use super::{Place, able, elsewhere, goes_on, is_open, share_locks};
use crate::claude::Begins;
use crate::delivery::{Claimed, given, in_time, set_status};
use crate::line::{self, Line as _};
use crate::{Agent, Homes, LiveSession, Res, SCHEMA, accounts, cut_off, note_of};
use agentmind::models::Choice;
use agentmind::store::Store;
use now::Note;
use session::Opens;
pub use session::Session;
use std::path::Path;
use std::time::Instant;

pub fn ids() -> Vec<String> {
    line::all::<Session>().iter().map(|session| session.id()).collect()
}

pub(super) fn signed_in(home: &Path) -> Res<()> {
    let own = accounts::codex(home);
    match accounts::signed_in(Agent::Codex, own)? {
        true => Ok(()),
        false if own.is_some() => Err(crate::agents::SIGNED_OUT.into()),
        false => Err("Codex is not signed in on this computer. Run codex login there.".into()),
    }
}

/// Can take a minute.
pub fn start(homes: &Homes, folder: &Path, begins: Begins, text: &str, choice: &Choice) -> Res<String> {
    let home = begins.own.unwrap_or(&homes.codex);
    signed_in(home)?;
    share_locks(homes, home)?;
    let opens = begins.from.map_or(Opens::New, Opens::Copy);
    let session = Session::open(&homes.data, &Place::of(home), folder, opens, begins.sender)?;
    line::keep(session.clone());
    let id = session.id();
    let key = crate::local::uuid()?;
    session.choose(choice).and_then(|()| session.say(text, &key)).inspect_err(|_| {
        line::end(&id);
        cut_off::over(&homes.data, Agent::Codex, &id);
    })?;
    Ok(id)
}

/// An error says that nothing was sent, or that nobody knows.
pub fn go_on(store: &Store, data: &Path, place: &Place, live: &LiveSession, followup: &Claimed) -> Res<()> {
    let Claimed { text, key, choice, .. } = followup;
    // Opening Codex can take a minute and more.
    let since = Instant::now();
    let mut runs = line::own::<Session>(&live.session);
    if let Some(session) = runs.as_ref().filter(|session| followup.now && session.busy()) {
        let Said::Words(words) = said(&live.session, text, || session.commands())? else {
            return Err("Codex takes this command only between two turns, so nothing was sent.".into());
        };
        if session.steer(&words, key)? {
            return Ok(());
        }
    }
    if let Some(other) = runs.take_if(|session| session.sender != followup.sender) {
        other.close();
        other.settle(store)?;
    }
    let session = match runs {
        Some(session) => session,
        None => {
            let folder = Path::new(&live.cwd);
            able(goes_on(), folder)?;
            signed_in(&place.login)?;
            let opened = Session::open(data, place, folder, Opens::Old(&live.session), followup.sender.as_deref());
            // Somebody opened it at this moment, so Codex sees to it that nobody else writes in it.
            if opened.is_err() && is_open(&place.home, &live.session) {
                return elsewhere(place, live, followup);
            }
            let session = opened?;
            line::keep(session.clone());
            session
        }
    };
    if text.is_empty() {
        return Ok(());
    }
    let said = said(&live.session, text, || session.commands())?;
    session.choose(choice)?;
    in_time(since)?;
    match said {
        Said::Words(words) => session.say(&words, key),
        Said::Asks(method, params) => session.turn(method, params, None),
    }
}

fn settle(store: &Store, session: &Session) -> Res<()> {
    let (id, notes) = (&session.id(), session.notes());
    if !notes.is_empty() {
        store.conn.execute_batch(SCHEMA)?;
    }
    let turns = |key: &str, status: &str| match given(store, id, key)? {
        Some(row) => set_status(store, id, row, status),
        None => Ok(()),
    };
    for note in notes {
        match note {
            Note::Read(key) => turns(&key, "sent")?,
            Note::Unread(key) => turns(&key, "waiting")?,
            Note::Failed(why, unread) => {
                let row = unread.map(|key| given(store, id, &key)).transpose()?.flatten();
                cut_off::fails(store, id, row, &why)?;
            }
            Note::Log(what, why) => note_of(&store.conn, Some(Agent::Codex), id, what, &why),
        }
    }
    Ok(())
}
