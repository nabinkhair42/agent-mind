//! What the agent asks before it goes on, at the top of the tray, with the answers.

use super::Composer;
use super::pieces::small_button;
use crate::theme;
use crate::ui::secret;
use agentmind_desktop::graph::{Answer, Permission, Session};
use agentmind_desktop::words;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Composer {
    /// What the agent asks now, as the live line has it.
    pub fn asks(&mut self, permission: Option<Permission>, cx: &mut Context<Self>) {
        if self.permission != permission {
            self.permission = permission;
            cx.notify();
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
            if let Err(why) = cx.background_spawn(async move { backend.permit(&to, &id, &answer) }).await {
                shared.drafts().trouble(&session, format!("Your answer did not arrive. {}", words::plainly(&why)));
                let _ = this.update(cx, |this, cx| {
                    this.answering.take_if(|answering| *answering == asked);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn question(&self, session: &Session, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let asked = self.permission.as_ref()?;
        let theme = cx.theme();
        let title = words::wants(asked, session);
        let done = self.answering.as_ref() == Some(&asked.id);
        let text = (!asked.text.trim().is_empty()).then(|| {
            div()
                .id("asked")
                .max_h(theme::QUEUE.min(window.viewport_size().height * theme::QUEUE_SHARE))
                .overflow_y_scroll()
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
            .p(theme::NEAR)
            .gap(theme::CLOSE);
        let card = card
            .child(div().text_size(theme::BODY).child(secret::line("asked-title", &title, cx)))
            .children(text)
            .children(lasting)
            .children(answers);
        Some(card.when(!self.queue.is_empty(), |d| d.border_b_1().border_color(cx.theme().border)).into_any_element())
    }
}
