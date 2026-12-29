//! The wish lists in memory, for every page that changes them, and the tab of a session with its own.

mod card;
mod column;
mod moving;

pub use column::{Column, OpenWish};

use super::Shared;
use super::parts::{Toast, Tone};
use agentmind_desktop::app::{App as Backend, Reply, Wish, Wishes};
use agentmind_desktop::drafts::{Mentioned, whole};
use agentmind_desktop::graph::Session;
use agentmind_desktop::wishes::{chat, shown};
use agentmind_desktop::words;
use gpui_kit::*;
use std::rc::Rc;

/// The key of the toast. There is one at a time, so Undo is for the last change.
const TOAST: &str = "wish";

pub struct Entry {
    pub wish: Wish,
    pictures: usize,
    words: SharedString,
}

#[derive(Default)]
pub struct List {
    at: i64,
    all: Vec<Rc<Entry>>,
    paused: Vec<String>,
    /// The one whose session is about to start.
    pub starts: Option<String>,
    /// One is on its way to another place, and the next move has to wait.
    moves: bool,
}

impl List {
    /// One that was read before the last change is dropped.
    pub fn take(&mut self, now: Wishes, cx: &mut Context<Self>) {
        if now.at > self.at {
            let entry = |wish: Wish| {
                let (pictures, words) = shown(&wish.text);
                Rc::new(Entry { wish, pictures, words: words.into() })
            };
            (self.at, self.paused) = (now.at, now.paused);
            self.all = now.all.into_iter().map(entry).collect();
            cx.notify();
        }
    }

    pub fn get(&self, id: &str) -> Option<&Wish> {
        self.all.iter().map(|entry| &entry.wish).find(|wish| wish.id == id)
    }

    /// With those of the earlier sessions of its chat.
    pub fn of(&self, session: &Session) -> Vec<Rc<Entry>> {
        self.all.iter().filter(|entry| chat(session).any(|id| id == entry.wish.session)).cloned().collect()
    }

    /// Those of version 0.8.7, which belong to no session.
    fn of_project(&self, project: &str) -> Vec<Rc<Entry>> {
        let fits = |wish: &Wish| wish.session.is_empty() && wish.project == project;
        self.all.iter().filter(|entry| fits(&entry.wish)).cloned().collect()
    }

    fn is_paused(&self, session: &Session) -> bool {
        chat(session).any(|id| self.paused.iter().any(|paused| paused == id))
    }
}

/// A text on its way to the list. It goes back to its draft when it was not saved, and with Undo.
pub struct Idea {
    /// As the graph here knows it.
    pub session: String,
    pub words: String,
    pub named: Vec<Mentioned>,
    /// The key of the draft, and all that stood in the box.
    pub from: (String, String),
}

/// Not on the window's thread. The list shows what came of it before the next overview does.
pub async fn change<T: Send + 'static>(
    shared: &Shared,
    change: impl FnOnce(&Backend) -> Reply<(T, Wishes)> + Send + 'static,
    cx: &mut AsyncWindowContext,
) -> Reply<T> {
    let backend = shared.backend.clone();
    let (done, now) = cx.background_spawn(async move { change(&backend) }).await?;
    let _ = cx.update(|_, cx| shared.wishes.update(cx, |list, cx| list.take(now, cx)));
    Ok(done)
}

async fn save(
    shared: &Shared,
    session: String,
    words: String,
    named: Vec<Mentioned>,
    cx: &mut AsyncWindowContext,
) -> Reply<String> {
    let add =
        move |backend: &Backend| backend.add_wish(&session, &whole(&words, &named, |id| backend.mention(id, true))?);
    change(shared, add, cx).await
}

pub fn refused(title: &'static str, why: &str, window: &mut Window, cx: &mut App) {
    Toast::new(TOAST, Tone::Bad, title).about(words::plainly(why)).show(window, cx);
}

impl Shared {
    /// `show` draws the draft again, where it is on the screen.
    pub fn wish(&self, idea: Idea, show: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
        let shared = self.clone();
        let Idea { session, words, named, from: (key, text) } = idea;
        window
            .spawn(cx, async move |cx| {
                let added = save(&shared, session, words, named, cx).await;
                if added.is_err() {
                    shared.drafts().give_back(&key, &text);
                }
                let _ = cx.update(|window, cx| match added {
                    Ok(id) => {
                        let undo = move |window: &mut Window, cx: &mut App| {
                            shared.drafts().give_back(&key, &text);
                            shared.save_drafts(cx);
                            show(window, cx);
                            let id = id.clone();
                            shared.change_wishes(move |backend| backend.drop_wish(&id), window, cx);
                        };
                        Toast::new(TOAST, Tone::Good, "On the wish list").act("Undo", undo).show(window, cx);
                    }
                    Err(why) => {
                        shared.save_drafts(cx);
                        show(window, cx);
                        refused("The wish was not saved", &why, window, cx);
                    }
                });
            })
            .detach();
    }

    fn change_wishes(
        &self,
        ask: impl FnOnce(&Backend) -> Reply<Wishes> + Send + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shared = self.clone();
        window
            .spawn(cx, async move |cx| {
                if let Err(why) = change(&shared, |backend| Ok(((), ask(backend)?)), cx).await {
                    let _ = cx.update(|window, cx| refused("The wish was not changed", &why, window, cx));
                }
            })
            .detach();
    }

    fn delete_wish(&self, wish: Wish, window: &mut Window, cx: &mut App) {
        let shared = self.clone();
        window
            .spawn(cx, async move |cx| {
                let id = wish.id.clone();
                let done = change(&shared, move |backend| Ok(((), backend.drop_wish(&id)?)), cx).await;
                let _ = cx.update(|window, cx| {
                    if let Err(why) = done {
                        return refused("The wish was not deleted", &why, window, cx);
                    }
                    let undo = move |window: &mut Window, cx: &mut App| {
                        let was = wish.clone();
                        let ask =
                            move |backend: &Backend| backend.keep_wish(&was.id, &was.session, &was.project, &was.text);
                        shared.change_wishes(ask, window, cx);
                    };
                    Toast::new(TOAST, Tone::Good, "Wish deleted").act("Undo", undo).show(window, cx);
                });
            })
            .detach();
    }

    /// It stands there at once, and goes back when that was refused.
    fn move_wish(&self, id: String, before: Option<String>, window: &mut Window, cx: &mut App) {
        let was = self.wishes.update(cx, |list, cx| {
            let was = list.all.clone();
            if let Some(from) = list.all.iter().position(|entry| entry.wish.id == id) {
                let entry = list.all.remove(from);
                let to = list.all.iter().position(|entry| Some(&entry.wish.id) == before.as_ref());
                list.all.insert(to.unwrap_or(list.all.len()), entry);
            }
            list.moves = true;
            cx.notify();
            was
        });
        let shared = self.clone();
        cx.spawn({
            let window = window.window_handle();
            async move |cx| {
                let backend = shared.backend.clone();
                let moved = cx.background_spawn(async move { backend.move_wish(&id, before.as_deref()) }).await;
                // Also without a window, because the list outlives it.
                let refusal = shared.wishes.update(cx, |list, cx| {
                    list.moves = false;
                    cx.notify();
                    match moved {
                        Ok(now) => {
                            list.take(now, cx);
                            None
                        }
                        Err(why) => {
                            list.all = was;
                            Some(why)
                        }
                    }
                });
                if let Some(why) = refusal {
                    let _ = window.update(cx, |_, window, cx| refused("The wish was not moved", &why, window, cx));
                }
            }
        })
        .detach();
    }
}
