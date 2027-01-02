//! The wish lists are the same on all connected devices. Each tells the others what they do not have yet (ADR 0041).

mod runs;

use crate::agents::PAUSE;
use crate::team::{Others, give};
use agentmind::pictures;
use agentmind::store::{Store, Wish, held};
use agentmind_sync::{self as sync, Delivery, Team};
pub(crate) use runs::{Runs, run_wish};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;
use tokio::task::block_in_place;
use tokio::time::timeout;

/// What the other devices have, by their ids and that of the wish, with `changed` and `placed`.
#[derive(Default)]
pub(crate) struct Told {
    all: Mutex<HashMap<(String, String), (i64, i64)>>,
    pub news: Notify,
}

impl Told {
    pub fn note(&self, computer: &str, wish: &Wish) {
        held(&self.all).insert((computer.into(), wish.id.clone()), (wish.changed, wish.placed));
    }

    fn forget(&self, computer: &str) {
        held(&self.all).retain(|(of, _), _| of != computer);
    }

    /// The latest first, because mostly that is all which is new.
    fn left(&self, computer: &str, mut wishes: Vec<Wish>) -> Vec<Wish> {
        let all = held(&self.all);
        let has = |wish: &Wish| all.get(&(computer.into(), wish.id.clone())) == Some(&(wish.changed, wish.placed));
        wishes.retain(|wish| !has(wish));
        wishes.sort_by_key(|wish| std::cmp::Reverse(wish.changed.max(wish.placed)));
        wishes
    }
}

impl Others {
    // shortcut: one after the other, so a device that hangs holds up the next, tell them apart when a person has many.
    pub(crate) async fn share_wishes(self: Arc<Self>, team: Arc<Team>, store: Arc<Mutex<Store>>, data: PathBuf) {
        loop {
            for near in self.near().iter().filter(|near| near.link.online()) {
                // Without a number it has an older AgentMind.
                match near.live.wish_lists {
                    Some(at) if block_in_place(|| held(&store).wishes_at()).is_ok_and(|ours| ours != at) => {
                        if let Err(e) = self.tell_wishes(&team, &store, &data, &near.peer.id).await {
                            eprintln!("agentmind: the wish list was not shared: {e}");
                        }
                    }
                    Some(_) => {}
                    None => self.wishes.forget(&near.peer.id),
                }
            }
            let _ = timeout(PAUSE, self.wishes.news.notified()).await;
        }
    }

    /// Ends when the device cannot be reached, and the next round goes on.
    async fn tell_wishes(&self, team: &Team, store: &Mutex<Store>, data: &Path, computer: &str) -> sync::Res<()> {
        let all = block_in_place(|| {
            let store = held(store);
            let mut all = store.all_wishes()?;
            // A device with chosen projects hears only of the wishes of their sessions (ADR 0055).
            if let Some(projects) = store.shared_with(computer).projects() {
                // `writer` is the title of the session itself.
                all.retain(|wish| {
                    !wish.session.is_empty() && store.holds(projects, &format!("session:{}", wish.session))
                });
            }
            Ok::<_, rusqlite::Error>(all)
        })?;
        for wish in self.wishes.left(computer, all.clone()) {
            let text = match give(team, data, computer, &wish.text).await {
                Ok(text) => text,
                // A picture is gone or finds no room there. The words still count.
                Err(Delivery::Refused(_)) => pictures::noted(&wish.text).into_owned(),
                Err(_) => return Ok(()),
            };
            match team.wish(computer, Wish { text, ..wish.clone() }).await {
                Ok(at) if block_in_place(|| held(store).wishes_at())? == at => {
                    all.iter().for_each(|wish| self.wishes.note(computer, wish));
                    return Ok(());
                }
                Ok(_) => {}
                // It would refuse this one each time.
                Err(sync::Error::Told(why)) => eprintln!("agentmind: a wish was not taken there: {why}"),
                Err(_) => return Ok(()),
            }
            self.wishes.note(computer, &wish);
        }
        Ok(())
    }
}
