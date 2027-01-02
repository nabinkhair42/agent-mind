//! What an agent asks, or what its own check stopped: the same card below the prompt box and on the page Needs you.

use super::asking::Asking;
use crate::ui::Shared;
use agentmind_desktop::graph::{Answer, Blocked, Permission, Session};
use agentmind_desktop::words;
use gpui_kit::*;

pub enum Went {
    /// The person allowed what the check stopped, with these words for the agent.
    AllowOnce(String),
    /// The agent has the answer to this question, or the person left what was stopped.
    Answered(String),
    /// The own words of a question that had the keyboard are gone.
    GaveBack,
}

pub struct Question {
    pub(super) shared: Shared,
    pub(super) id: String,
    pub(super) permission: Option<Permission>,
    /// The engine says that this answer is on its way.
    pub(super) answered: bool,
    pub(super) answering: Option<String>,
    pub(super) asked: ScrollHandle,
    pub(super) asking_words: Option<Entity<Asking>>,
    /// What the agent's own check stopped, and the one that the person answered or left.
    pub(super) blocked: Option<Blocked>,
    pub(super) left_blocked: Option<String>,
    /// Only this card has the blue button. Below the prompt box it is always there.
    pub chosen: bool,
    /// Every answer that left, with its question.
    #[cfg(test)]
    pub sent: Vec<(String, Answer)>,
}

/// What the card needs of the place where it stands.
pub struct Around {
    /// Rows of the queue stand below it.
    pub above_queue: bool,
    /// The prompt box takes text now.
    pub open: bool,
    /// Own words may take the keyboard when they come.
    pub may_take: bool,
}

impl EventEmitter<Went> for Question {}

impl Question {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            id: String::new(),
            permission: None,
            answered: false,
            answering: None,
            asked: ScrollHandle::new(),
            asking_words: None,
            blocked: None,
            left_blocked: None,
            chosen: true,
            #[cfg(test)]
            sent: Vec::new(),
        }
    }

    pub fn of(&mut self, session: &Session) {
        self.id.clone_from(&session.id);
    }

    pub fn choose(&mut self, chosen: bool, cx: &mut Context<Self>) {
        if self.chosen != chosen {
            self.chosen = chosen;
            self.asking_words
                .iter()
                .for_each(|asking| asking.update(cx, |asking, cx| (asking.chosen = chosen, cx.notify()).1));
            cx.notify();
        }
    }

    pub fn permission(&self) -> Option<&Permission> {
        self.permission.as_ref()
    }

    /// The own words of the question, when it has some.
    pub fn asking(&self) -> Option<&Entity<Asking>> {
        self.asking_words.as_ref()
    }

    /// What the card asks now, so that a change is seen: the name of the question, or of what was stopped.
    pub fn now_asks(&self) -> Option<&str> {
        let shown = self.permission.as_ref().map(|asked| asked.id.as_str());
        shown.or_else(|| self.shown_blocked().map(|blocked| blocked.id.as_str()))
    }

    pub(super) fn shown_blocked(&self) -> Option<&Blocked> {
        self.blocked.as_ref().filter(|blocked| self.left_blocked.as_ref() != Some(&blocked.id))
    }

    /// What its blue button does, for Enter on the page Needs you. "Allow for this session" is never that. False when it
    /// has none.
    pub fn press(&mut self, session: &Session, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(asking) = self.asking_words.clone() {
            let presses = asking.read(cx).presses(cx);
            if presses {
                asking.update(cx, |asking, cx| asking.next(window, cx));
            }
            return presses;
        }
        if let Some(asked) = self.permission.as_ref() {
            let done = self.answered || self.answering.as_ref() == Some(&asked.id);
            let allows = (asked.open && !done).then(|| asked.id.clone());
            let pressed = allows.is_some();
            allows.into_iter().for_each(|id| self.permit(id, Answer::Allow, cx));
            return pressed;
        }
        let open = self.shown_blocked().is_some_and(|blocked| blocked.open && words::sending(session).is_ok());
        if let Some(seen) = self.shown_blocked().map(|blocked| blocked.id.clone()).filter(|_| open) {
            self.allow_once(&seen, cx);
        }
        open
    }

    /// Its choices, or its own words, take the keyboard. False when it has none that can be answered here.
    pub fn focus_answers(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(asking) = self.asking_words.clone().filter(|asking| asking.read(cx).is_open()) else { return false };
        asking.update(cx, |asking, cx| asking.focus_lit(window, cx));
        true
    }

    /// Whether the person can answer it here.
    pub fn answerable(&self, session: &Session) -> bool {
        let blocked = self.shown_blocked().is_some_and(|blocked| blocked.open && words::sending(session).is_ok());
        self.permission.as_ref().map_or(blocked, |asked| asked.answerable())
    }

    /// Both kinds, the question first. None when it shows nothing.
    pub fn card(
        &mut self,
        session: &Session,
        around: &Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let question = self.question(session, around, window, cx);
        question.or_else(|| self.blocked_card(session, around, cx))
    }
}
