//! Each change gives back the lists as they are then, so that the window need not wait for the next overview.

use super::{App, Reply, text};
use crate::agents::bare;
use agentmind::store::{Store, held};
pub use agentmind::store::{Wish, wisher};
use agentmind_messaging as messaging;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Wishes {
    /// Of all sessions, and of each the next one first.
    pub all: Vec<Wish>,
    /// The sessions whose list waits, by the ids of `Wish::session`.
    pub paused: Vec<String>,
    /// Only grows, so lists with a lower one are from before.
    pub at: i64,
}

impl App {
    /// Also gives its id.
    pub fn add_wish(&self, session: &str, words: &str) -> Reply<(String, Wishes)> {
        if let Some((computer, _)) = self.elsewhere(session)?
            && !self.graph()?.store().is_mine(&computer).map_err(text)?
        {
            return Err("Only the sessions of your own devices have a wish list.".into());
        }
        self.change_wishes(|store| store.add_wish(wisher(session), words, ""))
    }

    /// New words, or another session. One that was deleted is back with it. `project` counts only without a session.
    pub fn keep_wish(&self, id: &str, session: &str, project: &str, words: &str) -> Reply<Wishes> {
        self.changed_wishes(|store| store.keep_wish(id, wisher(session), project, words))
    }

    pub fn drop_wish(&self, id: &str) -> Reply<Wishes> {
        self.changed_wishes(|store| store.drop_wish(id))
    }

    /// None is the end.
    pub fn move_wish(&self, id: &str, before: Option<&str>) -> Reply<Wishes> {
        self.changed_wishes(|store| store.move_wish(id, before))
    }

    /// The yes of the person to what an agent wrote.
    pub fn allow_wish(&self, id: &str) -> Reply<Wishes> {
        self.changed_wishes(|store| Ok(store.allow_wish(id)?))
    }

    /// `chat` is a session with its earlier ones.
    pub fn pause_wishes(&self, chat: &[String], on: bool) -> Reply<Wishes> {
        let chat: Vec<_> = chat.iter().map(|session| wisher(session)).collect();
        self.changed_wishes(|store| Ok(store.pause_wishes(&chat, on)?))
    }

    /// It is the next message of its session, whatever that does now. Only the device with the session sends it.
    pub fn start_wish(&self, session: &str, id: &str) -> Reply<Wishes> {
        if self.elsewhere(session)?.is_some() {
            return self.changed_wishes(|store| Ok(store.want_wish(id, true)?));
        }
        messaging::run_wish(&self.graph()?.store(), bare(session), id, true).map_err(text)?;
        self.agents.wake();
        self.changed_wishes(|_| Ok(()))
    }

    /// While the person edits it or starts a new task with it, its session does not get it. Only on this device, and only
    /// in memory, so the window's thread can call it.
    pub fn hold_wish(&self, id: &str, on: bool) {
        let mut all = held(&self.agents.held_wishes);
        let _ = if on { all.insert(id.into()) } else { all.remove(id) };
    }

    fn changed_wishes(&self, change: impl FnOnce(&Store) -> Result<(), agentmind::Error>) -> Reply<Wishes> {
        self.change_wishes(change).map(|((), wishes)| wishes)
    }

    fn change_wishes<T>(&self, change: impl FnOnce(&Store) -> Result<T, agentmind::Error>) -> Reply<(T, Wishes)> {
        let store = self.graph()?.store();
        let done = change(&store).map_err(text)?;
        self.team.wishes.news.notify_one();
        Ok((done, wishes(&store)?))
    }
}

pub(super) fn wishes(store: &Store) -> Reply<Wishes> {
    Ok(Wishes {
        all: store.wishes().map_err(text)?,
        paused: store.paused_wishes().map_err(text)?,
        at: store.wishes_at().map_err(text)?,
    })
}
