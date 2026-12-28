//! What the agent asks before it goes on, at the top of the tray, with the answers.

use super::Composer;
use super::asking::{Answered, Asking};
use super::pieces::small_button;
use crate::theme;
use crate::ui::{PAGE, PageDown, PageUp, scroll, secret};
use agentmind_desktop::graph::{Answer, Permission, Session};
use agentmind_desktop::words;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

/// Longer than a page takes to hear what the engine knows.
const PICTURE: Duration = Duration::from_secs(1);

impl Composer {
    /// What the agent asks now, as the live line has it, and whether an answer is on its way.
    pub fn asks(&mut self, permission: Option<Permission>, answering: bool, cx: &mut Context<Self>) {
        if (&self.permission, self.answered) == (&permission, answering) {
            return;
        }
        let same = self.permission.as_ref().map(|asked| &asked.id) == permission.as_ref().map(|asked| &asked.id);
        if let Some(id) = self.id().filter(|_| same && permission.is_some() && self.answered && !answering) {
            self.shared.drafts().trouble(&id, "It did not take your answer. Answer it again, or there.".into());
        }
        if !same {
            self.asked = ScrollHandle::new();
        }
        (self.permission, self.answered) = (permission, answering);
        cx.notify();
    }

    fn scroll_asked(&mut self, pages: f32, cx: &mut Context<Self>) {
        if self.asked.max_offset().y > px(0.) {
            scroll(&self.asked, pages);
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    fn permit(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let Some((session, asked)) = self.id().zip(self.permission.as_ref().map(|asked| asked.id.clone())) else {
            return;
        };
        self.answering = Some(asked.clone());
        let shared = self.shared.clone();
        shared.drafts().forgive(&session);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let backend = shared.backend.clone();
            let to = session.clone();
            let id = asked.clone();
            let done = cx.background_spawn(async move { backend.permit(&to, &id, &answer) }).await;
            // From now on the engine says whether the agent has it.
            let Err(why) = done else {
                cx.background_executor().timer(PICTURE).await;
                let _ = this.update(cx, |this, _| this.answering.take_if(|answering| *answering == asked));
                return;
            };
            {
                let _ = this.update(cx, |this, cx| {
                    this.answering.take_if(|answering| *answering == asked);
                    this.answered = false;
                    // When somebody else was first, the question is gone and there is nothing to say.
                    if this.permission.as_ref().is_some_and(|still| still.id == asked) {
                        shared
                            .drafts()
                            .trouble(&session, format!("Your answer did not arrive. {}", words::plainly(&why)));
                    }
                    if let Some(asking) = this.asking_words.as_ref().filter(|asking| asking.read(cx).id == asked) {
                        asking.update(cx, |asking, _| asking.sent = false);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// What the person says to the present question, when it asks in words.
    fn in_words(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Asking>> {
        let asked = self.permission.as_ref().filter(|asked| !asked.asks.is_empty() || !asked.reads.is_empty());
        // Codex counts its questions, so another session can have one with the same name.
        let (open, all) = match asked {
            Some(asked) if asked.asks.is_empty() => (false, &asked.reads),
            Some(asked) => (true, &asked.asks),
            None => (false, &Vec::new()),
        };
        let is =
            |asking: &Entity<Asking>, cx: &App| asked.is_some_and(|asked| asking.read(cx).asks(&asked.id, all, open));
        let same = self.asking_words.as_ref().map_or(asked.is_none(), |asking| is(asking, cx));
        if !same {
            let gone = self.asking_words.take().is_some_and(|gone| gone.read(cx).has_keyboard(window, cx));
            let empty = self.chooser.read(cx).whole(cx).trim().is_empty();
            // Never while the person writes.
            let takes = open && (gone || empty && self.input.focus_handle(cx).is_focused(window));
            self.asking_words = asked.map(|asked| {
                let (id, all, before) = (asked.id.clone(), all.clone(), self.shared.said.clone());
                let session = self.id().unwrap_or_default();
                let asking = cx.new(|cx| Asking::new(id, all, open, window, cx).keeps(session, before, window, cx));
                cx.subscribe(&asking, |this, _, Answered(all): &Answered, cx| {
                    this.permit(Answer::Says(all.clone()), cx)
                })
                .detach();
                asking
            });
            match &self.asking_words {
                Some(asking) if takes => asking.update(cx, |asking, cx| asking.focus(window, cx)),
                None if gone => self.focus(window, cx),
                _ => {}
            }
        }
        self.asking_words.clone()
    }

    pub(super) fn question(
        &mut self,
        session: &Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let in_words = self.in_words(window, cx);
        let asked = self.permission.as_ref()?;
        let theme = cx.theme();
        let title = words::wants(asked, session);
        let done = self.answered || self.answering.as_ref() == Some(&asked.id);
        // A plan is read here, and the questions stand with their choices.
        let whole = in_words.is_none() || asked.plan();
        let high = if asked.plan() { theme::MODELS_MENU } else { theme::QUEUE };
        let text = (whole && !asked.text.trim().is_empty()).then(|| {
            div()
                .id("asked")
                .max_h(high.min(window.viewport_size().height * theme::QUEUE_SHARE))
                .overflow_y_scroll()
                .track_scroll(&self.asked)
                .p(theme::CLOSE)
                .rounded(theme.radius)
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .text_size(theme::SMALL)
                .when(!asked.question, |d| {
                    d.font_family(theme.mono_font_family.clone()).text_size(theme.mono_font_size)
                })
                .child(secret::whole("asked-text", &asked.text, cx))
        });
        // It can be more than this one time, so it stands there before anybody clicks.
        let lasting = asked.lasting.as_ref().map(|rule| {
            h_flex()
                .id("lasting")
                .test_support()
                .role(Role::Status)
                .aria_label(format!("For this session: {rule}"))
                .items_start()
                .gap(theme::CLOSE)
                .text_size(theme::SMALL)
                .text_color(theme.muted_foreground)
                .child(div().flex_none().child("For this session:"))
                .child(div().flex_1().min_w_0().child(secret::whole("lasting-rule", rule, cx)))
        });
        let answers = asked.open.then(|| {
            h_flex()
                .justify_end()
                .flex_wrap()
                .gap(theme::CLOSE)
                .child(
                    small_button("deny", "Deny", cx)
                        .disabled(done)
                        .on_click(cx.listener(|this, _, _, cx| this.permit(Answer::Deny, cx))),
                )
                .children(asked.lasting.is_some().then(|| {
                    small_button("allow-session", "Allow for this session", cx)
                        .disabled(done)
                        .on_click(cx.listener(|this, _, _, cx| this.permit(Answer::AllowSession, cx)))
                }))
                .child(
                    small_button("allow", "Allow", cx)
                        .primary()
                        .disabled(done)
                        .on_click(cx.listener(|this, _, _, cx| this.permit(Answer::Allow, cx))),
                )
        });
        let card = v_flex()
            .id("permission")
            .test_support()
            .role(Role::Alert)
            .aria_label(title.clone())
            // From its answers a long command or plan can be read to its end.
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.scroll_asked(-PAGE, cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.scroll_asked(PAGE, cx)))
            .p(theme::NEAR)
            .gap(theme::CLOSE);
        let card = card
            // A question is its own title, and the header says that the agent asks.
            .children(whole.then(|| div().text_size(theme::BODY).child(secret::line("asked-title", &title, cx))))
            .children(text)
            .children(lasting)
            .children(answers)
            .children(in_words);
        Some(card.when(!self.queue.is_empty(), |d| d.border_b_1().border_color(cx.theme().border)).into_any_element())
    }
}
