//! The page with the words of a wish in it. The draft of a plain task waits meanwhile, and new words go into the wish.

use super::{DRAFT, NewTask, Stage};
use crate::ui::wishes::{Idea, change, refused};
use agentmind_desktop::app::Wish;
use agentmind_desktop::drafts::whole;
use gpui_kit::*;
use std::time::Duration;

/// After the last letter.
const SAVES: Duration = Duration::from_secs(1);

pub(super) struct Wished {
    pub(super) wish: Wish,
    /// The text in the box, as it was shown or last saved.
    pub(super) was: String,
    pub(super) saving: Task<()>,
}

impl Wished {
    pub(super) fn new(wish: Wish) -> Self {
        Self { wish, was: String::new(), saving: Task::ready(()) }
    }
}

impl NewTask {
    /// Shows the wish, or else the draft.
    pub(super) fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = {
            let mut drafts = self.shared.drafts();
            match &self.wish {
                Some(wished) => drafts.sentence(&wished.wish.text),
                None => drafts.text(DRAFT).to_string(),
            }
        };
        let (content, end) = self.chooser.update(cx, |chooser, cx| chooser.show(&text, cx));
        self.text.update(cx, |text, cx| {
            text.set_value(content, window, cx);
            text.set_selected_range(end..end, cx);
        });
        let was = self.chooser.read(cx).whole(cx);
        if let Some(wished) = &mut self.wish {
            wished.was = was;
        }
        cx.notify();
    }

    pub(super) fn save_wish_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saving = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAVES).await;
            let _ = this.update_in(cx, |this, window, cx| this.save_wish(window, cx));
        });
        if let Some(wished) = &mut self.wish {
            wished.saving = saving;
        }
    }

    /// An empty box changes nothing, because a wish has words.
    fn save_wish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, named) = (self.chooser.read(cx).whole(cx), self.chooser.read(cx).named(cx));
        let writes = self.stage == Stage::Writing && !text.trim().is_empty();
        let Some(wished) = self.wish.as_mut().filter(|wished| writes && text != wished.was) else { return };
        let Wish { id, project, .. } = wished.wish.clone();
        if self.shared.wishes.read(cx).get(&id).is_none() {
            // It went away meanwhile, but not what the person writes here now.
            self.wish = None;
            self.shared.drafts().give_back(DRAFT, &text);
            self.shared.save_drafts(cx);
            return self.fill(window, cx);
        }
        let was = std::mem::replace(&mut wished.was, text.clone());
        let shared = self.shared.clone();
        cx.spawn_in(window, async move |this, cx| {
            let now = id.clone();
            let ask = move |backend: &agentmind_desktop::app::App| {
                let text = whole(&text, &named, |id| backend.mention(id, true))?;
                Ok(((), backend.keep_wish(&now, &project, &text)?))
            };
            let Err(why) = change(&shared, ask, cx).await else { return };
            let _ = this.update(cx, |this, _| {
                if let Some(wished) = this.wish.as_mut().filter(|wished| wished.wish.id == id) {
                    wished.was = was;
                }
            });
            let _ = cx.update(|window, cx| refused("The wish was not saved", &why, window, cx));
        })
        .detach();
    }

    /// It changed or went away on the board, in another program or on another device.
    pub(super) fn follow_wish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.chooser.read(cx).whole(cx);
        let Some(wished) = &mut self.wish else { return };
        if self.stage != Stage::Writing || text != wished.was {
            return;
        }
        let now = self.shared.wishes.read(cx).get(&wished.wish.id).cloned();
        if now.as_ref() == Some(&wished.wish) {
            return;
        }
        match now {
            // What was typed here comes back with other spaces at its ends.
            Some(now) if self.shared.drafts().sentence(&now.text).trim() == text.trim() => wished.wish = now,
            now => {
                self.wish = now.map(Wished::new);
                self.fill(window, cx);
            }
        }
    }

    pub(super) fn leave_wish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One that starts stays until that has ended.
        if self.stage == Stage::Writing && self.wish.is_some() {
            self.save_wish(window, cx);
            self.wish = None;
            self.fill(window, cx);
        }
    }

    /// Whether this page can put its text on the list, and whether there is one to put.
    pub(super) fn wishes(&self, cx: &App) -> Option<bool> {
        let text = self.chooser.read(cx).whole(cx);
        // What another agent goes on with is about now, and no wish for later.
        let handed = self.shared.drafts().handed.as_ref().is_some_and(|handed| text.contains(&handed.name));
        let ready = self.stage == Stage::Writing && !text.trim().is_empty() && !self.chooser.read(cx).adding();
        (!self.forks() && self.wish.is_none() && !handed).then(|| ready && self.folder(cx).is_some())
    }

    /// `words` are the text without the command.
    pub(super) fn wish_for(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.folder(cx).map(|folder| folder.project.clone()) else { return };
        let (text, named) = (self.chooser.read(cx).whole(cx), self.chooser.read(cx).named(cx));
        self.shared.drafts().write(DRAFT, String::new());
        self.shared.save_drafts(cx);
        self.fill(window, cx);
        self.focus(window, cx);
        let page = cx.weak_entity();
        let show = move |window: &mut Window, cx: &mut App| {
            let _ = page.update(cx, |page, cx| {
                if page.stage == Stage::Writing && page.wish.is_none() {
                    page.fill(window, cx);
                }
            });
        };
        self.shared.wish(Idea { project, words, named, from: (DRAFT.into(), text) }, show, window, cx);
    }
}
