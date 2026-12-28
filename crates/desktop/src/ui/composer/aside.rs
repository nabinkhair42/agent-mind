use super::{Composer, Did};
use agentmind_desktop::aside;
use gpui_kit::*;

impl Composer {
    /// `/btw` goes to the tab beside the conversation and never to the agent. Returns whether the box held that.
    pub(super) fn ask_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.input.read(cx).value().to_string();
        let Some((session, question)) = self.session.clone().zip(aside::question(&text)) else { return false };
        cx.emit(Did::Aside(question.into()));
        // Where nobody answers it, the words stay for a follow-up.
        if !question.is_empty() && !aside::answers(&session) {
            return true;
        }
        if self.edited().is_some() {
            self.stop_editing(window, cx);
            return true;
        }
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        // A copy gets only words, so pictures stay in the box.
        let left = self.chooser.read(cx).whole(cx);
        self.shared.drafts().write(&session.id, left);
        self.shared.save_drafts(cx);
        cx.notify();
        true
    }

    /// Above what the person has written. It is never sent by itself.
    pub fn quote(&mut self, answer: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let mut quote = aside::quote(answer);
        // The person writes on below it.
        if self.chooser.read(cx).whole(cx).trim().is_empty() {
            quote += "\n\n";
        }
        self.shared.drafts().add_later(&id, &quote);
        self.refill(window, cx);
        self.shared.save_drafts(cx);
        cx.notify();
    }
}
