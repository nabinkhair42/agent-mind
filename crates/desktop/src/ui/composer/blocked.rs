//! What the agent's own check stopped, with the person's yes to it. That is a follow-up in documented words, never a rule.

use super::pieces::small_button;
use super::question::{Around, Question, Went};
use crate::theme;
use crate::ui::secret;
use agentmind_desktop::graph::{Blocked, Session};
use agentmind_desktop::words;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Question {
    pub fn blocks(&mut self, blocked: Option<Blocked>, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            self.blocked = blocked;
            cx.notify();
        }
    }

    fn leave_blocked(&mut self, cx: &mut Context<Self>) {
        self.left_blocked = self.blocked.as_ref().map(|blocked| blocked.id.clone());
        self.left_blocked.iter().for_each(|id| cx.emit(Went::Answered(id.clone())));
        cx.notify();
    }

    /// `seen` is the one that the person clicked on: another one can have come since.
    pub(super) fn allow_once(&mut self, seen: &str, cx: &mut Context<Self>) {
        let Some(blocked) = self.blocked.clone().filter(|now| now.id == seen) else { return };
        cx.emit(Went::AllowOnce(blocked.allowed()));
        self.leave_blocked(cx);
    }

    pub(super) fn blocked_card(
        &self,
        session: &Session,
        around: &Around,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let blocked = self.shown_blocked()?;
        let open = blocked.open && around.open && words::sending(session).is_ok();
        let theme = cx.theme();
        let title = words::blocked(session);
        let quiet = |words: AnyElement| div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(words);
        let text = div()
            .id("blocked-text")
            .max_h(theme::QUEUE)
            .overflow_y_scroll()
            .p(theme::CLOSE)
            .rounded(theme.radius)
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size)
            .child(secret::whole("blocked", &blocked.text, cx));
        let reason = (!blocked.reason.trim().is_empty())
            .then(|| div().text_size(theme::SMALL).child(secret::whole("blocked-reason", &blocked.reason, cx)));
        let seen = blocked.id.clone();
        let leave =
            small_button("leave-it", "Leave it", cx).on_click(cx.listener(|this, _, _, cx| this.leave_blocked(cx)));
        let allow = open.then(|| {
            small_button("allow-once", "Allow once", cx)
                .when(self.chosen, |b| b.primary())
                .on_click(cx.listener(move |this, _, _, cx| this.allow_once(&seen, cx)))
        });
        let card = v_flex()
            .id("blocked")
            .test_support()
            .role(Role::Alert)
            .aria_label(title.clone())
            .p(theme::NEAR)
            .gap(theme::CLOSE)
            .child(div().text_size(theme::BODY).child(title))
            .child(text)
            .children(reason)
            .child(quiet(words::about_blocked(session, open).into_any_element()))
            .child(h_flex().justify_end().gap(theme::CLOSE).child(leave).children(allow));
        Some(card.when(around.above_queue, |d| d.border_b_1().border_color(theme.border)).into_any_element())
    }
}
