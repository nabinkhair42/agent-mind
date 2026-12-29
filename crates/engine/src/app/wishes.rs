//! Each change gives back the list as it is then, so that the window need not wait for the next overview.

use super::{App, Reply, text};
use agentmind::store::Store;
pub use agentmind::store::Wish;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Wishes {
    /// The next one first.
    pub all: Vec<Wish>,
    /// Only grows, so a list with a lower one is from before.
    pub at: i64,
}

impl App {
    /// Also gives its id.
    pub fn add_wish(&self, project: &str, words: &str) -> Reply<(String, Wishes)> {
        self.change_wishes(|store| store.add_wish(project, words, ""))
    }

    /// New words or another project. One that was deleted is back with it.
    pub fn keep_wish(&self, id: &str, project: &str, words: &str) -> Reply<Wishes> {
        self.change_wishes(|store| store.keep_wish(id, project, words)).map(|(_, wishes)| wishes)
    }

    pub fn drop_wish(&self, id: &str) -> Reply<Wishes> {
        self.change_wishes(|store| store.drop_wish(id)).map(|(_, wishes)| wishes)
    }

    /// None is the end.
    pub fn move_wish(&self, id: &str, before: Option<&str>) -> Reply<Wishes> {
        self.change_wishes(|store| store.move_wish(id, before)).map(|(_, wishes)| wishes)
    }

    fn change_wishes<T>(&self, change: impl FnOnce(&Store) -> Result<T, agentmind::Error>) -> Reply<(T, Wishes)> {
        let store = self.graph()?.store();
        let done = change(&store).map_err(text)?;
        self.team.wishes.news.notify_one();
        Ok((done, wishes(&store)?))
    }
}

pub(super) fn wishes(store: &Store) -> Reply<Wishes> {
    Ok(Wishes { all: store.wishes().map_err(text)?, at: store.wishes_at().map_err(text)? })
}
