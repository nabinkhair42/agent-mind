//! Up before the first letter brings back what the person wrote before, and Down goes forward again. The draft waits
//! meanwhile among the drafts, so whatever fills the box anew shows that.

use super::Chooser;
use crate::ui::now;
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::drafts::{Named, before};
use agentmind_desktop::graph::Own;
use agentmind_desktop::mention;
use agentmind_desktop::pictures::{taken, with};
use gpui_kit::component::input::{MoveDown, MoveUp};
use gpui_kit::*;

/// So many tasks of a project are looked at.
const TASKS: usize = 100;

/// Whose messages come back.
#[derive(Clone, PartialEq)]
pub enum Before {
    /// Those in this session.
    In(String),
    /// Those that began a session of this project.
    Of(String),
    /// Questions on the side, the first first. They are in memory only.
    Asked(Vec<String>),
}

pub(super) struct Walk {
    of: Before,
    /// Of the box among the drafts.
    key: String,
    /// The latest first. The first one is what the person was writing.
    all: Vec<Own>,
    at: usize,
    /// All that stood in the box after the last step.
    shown: String,
    /// The steps that were asked for before the messages were there.
    steps: usize,
    reading: Option<Task<()>>,
}

impl Chooser {
    /// Called for each change of the text. None while an earlier message stands there unchanged, which is no draft. The
    /// caller keeps any other text.
    pub fn typed(&mut self, cx: &App) -> Option<String> {
        let text = self.whole(cx);
        if self.walk.as_ref().is_some_and(|walk| walk.shown == text) {
            return None;
        }
        self.settle(cx);
        Some(text)
    }

    /// What stands in the box is the draft from now on, and the one before it comes back with Up.
    pub fn settle(&mut self, cx: &App) {
        if let Some(walk) = self.walk.take().filter(|walk| walk.at > 0) {
            self.shared.drafts().set_aside(&walk.key, self.whole(cx), now());
        }
    }

    fn caret(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.text.update(cx, |text, cx| {
            let caret = text.selected_range();
            // An input method that is composing a word has the keys.
            (caret.is_empty() && text.marked_text_range(window, cx).is_none()).then_some(caret.start)
        })
    }

    fn back(&mut self, of: &Before, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.shown() || self.caret(window, cx) != Some(0) {
            return false;
        }
        if self.walk.as_ref().is_some_and(|walk| walk.of != *of) {
            self.settle(cx);
        }
        match &mut self.walk {
            Some(walk) if walk.reading.is_some() => walk.steps += 1,
            Some(_) => self.step(1, window, cx),
            None => {
                let shown = self.whole(cx);
                let reading = Some(self.read_before(of, key, shown.clone(), window, cx));
                let (of, key) = (of.clone(), key.into());
                self.walk = Some(Walk { of, key, all: Vec::new(), at: 0, shown, steps: 1, reading });
            }
        }
        true
    }

    fn forward(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let end = self.text.read(cx).value().len();
        if self.shown() || self.walk.is_none() || !self.caret(window, cx).is_some_and(|at| at == 0 || at == end) {
            return false;
        }
        match &mut self.walk {
            Some(walk) if walk.reading.is_some() => walk.steps = walk.steps.saturating_sub(1),
            _ => self.step(-1, window, cx),
        }
        true
    }

    fn read_before(
        &self,
        of: &Before,
        key: &str,
        draft: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let backend = self.shared.backend.clone();
        let [sent, aside] = self.shared.drafts().written(key);
        let read: Box<dyn FnOnce(&Backend) -> _ + Send> = match of.clone() {
            Before::In(session) => Box::new(move |backend| backend.own_messages(&session)),
            Before::Of(project) => {
                let sessions = self.shared.sessions.borrow();
                let of_it = sessions.iter().filter(|session| session.own_project() == project).take(TASKS);
                let ids: Vec<_> = of_it.map(|session| session.id.clone()).collect();
                Box::new(move |backend| backend.own_tasks(&ids))
            }
            Before::Asked(asked) => Box::new(move |_| Ok(asked_before(asked))),
        };
        cx.spawn_in(window, async move |this, cx| {
            let all = cx.background_spawn(async move {
                let known = read(&backend).unwrap_or_else(|e| {
                    eprintln!("agentmind: could not read the earlier messages: {e}");
                    Vec::new()
                });
                before(draft, known, sent, aside)
            });
            let all = all.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(walk) = &mut this.walk else { return };
                (walk.all, walk.reading) = (all, None);
                let steps = std::mem::take(&mut walk.steps);
                this.step(steps as isize, window, cx);
            });
        })
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut walk) = self.walk.take() else { return };
        let at = walk.at.saturating_add_signed(by).min(walk.all.len() - 1);
        if at != walk.at {
            walk.at = at;
            let Own { text, pictures, .. } = walk.all[at].clone();
            let text = if at > 0 { self.with_sessions(&text) } else { text };
            let (content, _) = self.show(&text, cx);
            self.text.update(cx, |field, cx| {
                field.set_value(content, window, cx);
                field.set_selected_range(0..0, cx);
            });
            walk.shown = self.whole(cx);
            if let Some((message, count)) = pictures {
                self.bring_pictures(message, count, cx);
            }
            let names = mention::names(&text).into_iter().map(String::from).collect();
            self.name_there(names, window, cx);
        }
        // Later there can be more of them.
        self.walk = Some(walk).filter(|walk| walk.at > 0);
        self.changed(cx);
    }

    /// Without the quotes below it. A session that is gone stays as plain words, because nothing can be sent about it.
    fn with_sessions(&self, text: &str) -> String {
        let (sessions, mut drafts) = (self.shared.sessions.borrow(), self.shared.drafts());
        for (id, name) in mention::quoted(text) {
            if sessions.iter().any(|session| session.is(id)) {
                drafts.named.insert(name.into(), Named::Session { id: id.into(), about: None });
            } else {
                drafts.named.remove(name);
            }
        }
        mention::sentence(text).into()
    }

    /// They can be in the agent's record only, or on another device.
    fn bring_pictures(&mut self, message: i64, count: usize, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        self.pictures.coming = Some(cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { backend.pictures_again(message) }).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.pictures.coming = None;
                let gone = found.len() < count;
                let was = this.whole(cx);
                this.hold(found.clone(), cx);
                let now = this.whole(cx);
                if let Some(walk) = this.walk.as_mut().filter(|walk| walk.shown == was) {
                    walk.shown = now;
                    let own = &mut walk.all[walk.at];
                    (own.text, own.pictures) = (with(&taken(&own.text).0, &found), None);
                }
                this.came(gone, cx);
            });
        }));
    }
}

/// Only their order counts here, so a draft that was set aside comes before them.
fn asked_before(asked: Vec<String>) -> Vec<Own> {
    asked.into_iter().zip(1..).map(|(text, at)| Own { at, text, pictures: None }).collect()
}

/// Takes the keys that the list and the text do not need. None where nothing comes back.
pub fn with_before(chooser: &Entity<Chooser>, before: Option<(Before, String)>, field: Div) -> Div {
    let Some((of, key)) = before else { return field };
    let (up, down) = (chooser.clone(), chooser.clone());
    field
        .capture_action(move |_: &MoveUp, window, cx| {
            if up.update(cx, |chooser, cx| chooser.back(&of, &key, window, cx)) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &MoveDown, window, cx| {
            if down.update(cx, |chooser, cx| chooser.forward(window, cx)) {
                cx.stop_propagation();
            }
        })
}
