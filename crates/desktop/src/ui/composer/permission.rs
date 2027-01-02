use super::asking::{Answered, Asking};
use super::pieces::small_button;
use super::question::{Around, Question, Went};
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

impl Question {
    pub fn asks(&mut self, permission: Option<Permission>, answering: bool, cx: &mut Context<Self>) {
        if (&self.permission, self.answered) == (&permission, answering) {
            return;
        }
        let same = self.permission.as_ref().map(|asked| &asked.id) == permission.as_ref().map(|asked| &asked.id);
        if same && permission.is_some() && self.answered && !answering && !self.id.is_empty() {
            self.shared.drafts().trouble(&self.id, "It did not take your answer. Answer it again, or there.".into());
            self.asking_words.iter().for_each(|asking| asking.update(cx, |asking, _| asking.sent = false));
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

    /// `asked` is the question that the person saw. Another one can have come since, and must not get this answer.
    pub(super) fn permit(&mut self, asked: String, answer: Answer, cx: &mut Context<Self>) {
        let session = self.id.clone();
        if session.is_empty() {
            return;
        }
        #[cfg(test)]
        self.sent.push((asked.clone(), answer.clone()));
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
                let _ = this.update(cx, |_, cx| cx.emit(Went::Answered(asked.clone())));
                cx.background_executor().timer(PICTURE).await;
                let _ = this.update(cx, |this, _| this.answering.take_if(|answering| *answering == asked));
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.answering.take_if(|answering| *answering == asked);
                this.answered = false;
                // When somebody else was first, the question is gone and there is nothing to say.
                if this.permission.as_ref().is_some_and(|still| still.id == asked) {
                    shared.drafts().trouble(&session, format!("Your answer did not arrive. {}", words::plainly(&why)));
                }
                if let Some(asking) = this.asking_words.as_ref().filter(|asking| asking.read(cx).id == asked) {
                    asking.update(cx, |asking, _| asking.sent = false);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn in_words(&mut self, may_take: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Asking>> {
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
            // Never while the person writes.
            let takes = open && (gone || may_take);
            self.asking_words = asked.map(|asked| {
                let (id, all, before) = (asked.id.clone(), all.clone(), self.shared.said.clone());
                let session = self.id.clone();
                let chosen = self.chosen;
                let asking = cx.new(|cx| {
                    let mut asking = Asking::new(id, all, open, window, cx).keeps(session, before, window, cx);
                    asking.chosen = chosen;
                    asking
                });
                let seen = asked.id.clone();
                cx.subscribe(&asking, move |this, _, Answered(all): &Answered, cx| {
                    this.permit(seen.clone(), Answer::Says(all.clone()), cx)
                })
                .detach();
                asking
            });
            match &self.asking_words {
                Some(asking) if takes => asking.update(cx, |asking, cx| asking.focus(window, cx)),
                None if gone => cx.emit(Went::GaveBack),
                _ => {}
            }
        }
        self.asking_words.clone()
    }

    pub(super) fn question(
        &mut self,
        session: &Session,
        around: &Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let in_words = self.in_words(around.may_take, window, cx);
        let asked = self.permission.as_ref()?;
        let theme = cx.theme();
        let title = words::wants(asked, session);
        let done = self.answered || self.answering.as_ref() == Some(&asked.id);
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
        let press = |answer: Answer| {
            let id = asked.id.clone();
            cx.listener(move |this, _, _, cx| this.permit(id.clone(), answer.clone(), cx))
        };
        let answers = asked.open.then(|| {
            h_flex()
                .justify_end()
                .flex_wrap()
                .gap(theme::CLOSE)
                .child(small_button("deny", "Deny", cx).disabled(done).on_click(press(Answer::Deny)))
                .children(asked.lasting.is_some().then(|| {
                    small_button("allow-session", "Allow for this session", cx)
                        .disabled(done)
                        .on_click(press(Answer::AllowSession))
                }))
                .child(
                    small_button("allow", "Allow", cx)
                        .when(self.chosen, |b| b.primary())
                        .disabled(done)
                        .on_click(press(Answer::Allow)),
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
            .children(whole.then(|| div().text_size(theme::BODY).child(secret::line("asked-title", &title, cx))))
            .children(text)
            .children(lasting)
            .children(answers)
            .children(in_words);
        Some(card.when(around.above_queue, |d| d.border_b_1().border_color(cx.theme().border)).into_any_element())
    }
}
