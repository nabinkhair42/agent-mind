use super::Shell;
use crate::theme;
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::secret;
use agentmind_desktop::app::{Answered, Approval, Plan, Wants, hide, unchecked};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Shell {
    /// Asks the person for what an agent wants, one after the other. Nothing of it happens before their click.
    pub(super) fn ask_approvals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(overview)) = &self.overview else { return };
        self.asked_already.retain(|id| overview.approvals.iter().any(|approval| approval.id == *id));
        if window.has_active_dialog(cx) {
            return;
        }
        // The engine still looks up the names of a start without a plan.
        let new = |approval: &&Approval| {
            !self.asked_already.contains(&approval.id)
                && (matches!(approval.what, Wants::Lead { .. }) || approval.plan.is_some())
        };
        let Some(approval) = overview.approvals.iter().find(new).cloned() else { return };
        self.asked_already.push(approval.id);
        let id = format!("session:{}", approval.session);
        let title = self.sessions.iter().find(|s| s.is(&id)).map_or("A session".into(), |s| hide(&s.title));
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let answer = |said: Answered| {
                let (this, approval) = (this.clone(), approval.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = this.update(cx, |this, cx| this.answer_approval(approval.clone(), said, window, cx));
                    true
                }
            };
            let (asks, about, verb) = match &approval.what {
                Wants::Lead { student } => {
                    ("Allow the control room?", words::wants_to_lead(&title, &hide(student)), "Allow for this run")
                }
                Wants::Start(_) => ("Start this session?", format!("“{title}” wants to begin it."), "Start"),
            };
            let alert = parts::asking(alert, asks, about, verb, cx)
                .cancel_text("Not now")
                .on_ok(answer(Answered::Yes))
                .on_cancel(answer(Answered::No));
            let Some(plan) = &approval.plan else { return alert };
            // Never for a mode without checks: that one is asked for each time.
            let free = plan.choice.mode.as_deref().is_some_and(unchecked);
            let always = (!free).then(|| {
                let always = answer(Answered::Always);
                parts::small(parts::normal("always", "Always for this session")).on_click(move |event, window, cx| {
                    always(event, window, cx);
                    window.close_dialog(cx);
                })
            });
            alert.child(drawn(plan, free, cx)).child(h_flex().pt(theme::NEAR).children(always))
        });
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
fn drawn(plan: &Plan, free: bool, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let facts = words::plan(plan).into_iter().map(|(name, value)| {
        let red = free && name == "Mode";
        h_flex()
            .items_start()
            .gap(theme::NEAR)
            .child(div().flex_none().w(theme::FACT).text_color(theme.muted_foreground).child(name))
            .child(div().flex_1().min_w_0().when(red, |d| d.text_color(theme.danger)).child(value))
    });
    let task = div()
        .id("task")
        .max_h(theme::PRINTED)
        .overflow_y_scroll()
        .p(theme::NEAR)
        .rounded(theme::ROW_RADIUS)
        .bg(theme.muted)
        .child(secret::whole("task", &hide(&plan.task), cx));
    v_flex()
        .w_full()
        .gap(theme::NEAR)
        .text_size(theme::BODY)
        .child(task)
        .child(v_flex().gap(theme::TIGHT).children(facts))
}
