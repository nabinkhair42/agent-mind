use super::Shell;
use crate::theme;
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::secret;
use crate::ui::transcript::facts;
use agentmind_desktop::app::{Answered, Approval, Login, Plan, Wants, hide, unchecked};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

impl Shell {
    /// Asks the person for what an agent wants, one after the other. Nothing of it happens before their click. A start that
    /// the page of its session shows is asked for once the person leaves that page.
    pub(super) fn ask_approvals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(overview)) = &self.overview else { return };
        self.asked_already.retain(|id| overview.approvals.iter().any(|approval| approval.id == *id));
        if window.has_active_dialog(cx) {
            return;
        }
        let page = self.session.as_ref().filter(|page| self.on_screen(cx).is_some() && page.read(cx).reads(window));
        // The same question stands there as a card (ADR 0042).
        let shown = |approval: &Approval| {
            page.is_some_and(|page| page.read(cx).session().is(&format!("session:{}", approval.session)))
        };
        // The engine still looks up the names of a start without a plan.
        let new = |approval: &&Approval| {
            !self.asked_already.contains(&approval.id)
                && (matches!(approval.what, Wants::Lead { .. }) || approval.plan.is_some() && !shown(approval))
        };
        let Some(approval) = overview.approvals.iter().find(new).cloned() else { return };
        self.asked_already.push(approval.id);
        let id = format!("session:{}", approval.session);
        let title = self.sessions.iter().find(|s| s.is(&id)).map_or("A session".into(), |s| hide(&s.title));
        let this = cx.weak_entity();
        // It comes by itself, so the keys that the person presses at this moment are meant for something else.
        let (typing, rest) = (window.focused_input(cx), cx.focus_handle());
        let still = rest.clone();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let answer = |said: Answered| {
                let (this, approval) = (this.clone(), approval.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = this.update(cx, |this, cx| this.answer_approval(approval.clone(), said, window, cx));
                    window.close_dialog(cx);
                }
            };
            let (asks, about, verb) = match &approval.what {
                Wants::Lead { student } => {
                    ("Allow the control room?", words::wants_to_lead(&title, &hide(student)), "Allow for this run")
                }
                Wants::Start(_) => ("Start this session?", format!("“{title}” wants to begin it."), "Start"),
            };
            let not_now = answer(Answered::No);
            let buttons = DialogFooter::new()
                .child(Button::new("not-now").label("Not now").on_click(answer(Answered::No)))
                .child(Button::new("yes").label(verb).primary().on_click(answer(Answered::Yes)));
            // Enter says yes only on the button itself.
            let alert = parts::asking(alert, asks, about, verb, cx).footer(buttons).on_ok(|_, _, _| false).on_cancel(
                move |event, window, cx| {
                    not_now(event, window, cx);
                    false
                },
            );
            let still = div().track_focus(&still);
            let Some(plan) = &approval.plan else { return alert.child(still) };
            let account = this.read_with(cx, |this, _| this.shared.backend.account_of(plan)).ok().flatten();
            // Never for a mode without checks: that one is asked for each time.
            let free = plan.choice.mode.as_deref().is_some_and(unchecked);
            let always = (!free).then(|| {
                parts::small(parts::normal("always", "Always for this session")).on_click(answer(Answered::Always))
            });
            alert
                .child(still.child(drawn(plan, account.as_ref(), free, cx)))
                .child(h_flex().pt(theme::NEAR).children(always))
        });
        typing.map_or(rest, |field| field.focus_handle(cx)).focus(window, cx);
    }

    fn answer_approval(&mut self, approval: Approval, said: Answered, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        let answering = cx.background_spawn(async move { backend.answer_approval(&approval, said) });
        cx.spawn_in(window, async move |this, cx| {
            let done = answering.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(why) = done {
                    Toast::new("approval", Tone::Bad, "That did not work").about(words::plainly(&why)).show(window, cx);
                }
                this.refresh();
            });
        })
        .detach();
    }
}

/// All that the person says yes to.
fn drawn(plan: &Plan, account: Option<&Login>, free: bool, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let task = div()
        .id("task")
        .max_h(theme::PRINTED)
        .overflow_y_scroll()
        .p(theme::NEAR)
        .rounded(theme::ROW_RADIUS)
        .bg(theme.muted)
        .child(secret::whole("task", &hide(&plan.task), cx));
    v_flex().w_full().gap(theme::NEAR).text_size(theme::BODY).child(task).child(facts(plan, account, free, cx))
}
