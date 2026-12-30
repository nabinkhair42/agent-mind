use super::Shell;
use crate::theme;
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::secret;
use crate::ui::transcript::facts;
use agentmind_desktop::app::{Answered, Approval, Login, Plan, Reply, Wants, hide, unchecked};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

impl Shell {
    /// Asks the person for what an agent wants, one after the other. Nothing of it happens before their click. A start that
    /// the page of its session shows is asked for once the person leaves that page.
    pub(super) fn ask_approvals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(overview)) = &self.overview else { return };
        self.asked_already.retain(|key| overview.approvals.iter().any(|approval| key_of(approval) == *key));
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
            !self.asked_already.contains(&key_of(approval))
                && (matches!(approval.what, Wants::Lead { .. }) || approval.plan.is_some() && !shown(approval))
        };
        let Some(approval) = overview.approvals.iter().find(new).cloned() else { return };
        self.asked_already.push(key_of(&approval));
        let id = format!("session:{}", approval.session);
        let title = self.sessions.iter().find(|s| s.is(&id)).map_or("A session".into(), |s| hide(&s.title));
        let this = cx.weak_entity();
        let answer = {
            let (this, approval) = (this.clone(), approval.clone());
            move |said: Answered, cx: &mut App| {
                this.update(cx, |this, cx| this.answer_approval(approval.clone(), said, cx))
                    .unwrap_or_else(|_| Task::ready(Ok(())))
            }
        };
        let (asks, about, verb) = match &approval.what {
            Wants::Lead { student } => {
                ("Allow the control room?", words::wants_to_lead(&title, &hide(student)), "Allow for this run")
            }
            Wants::Start(_) => ("Start this session?", format!("“{title}” wants to begin it."), "Start session"),
        };
        let (always, refused) = (answer.clone(), answer.clone());
        let mut question = parts::asking(asks, about, verb)
            .by_itself()
            .or("Not now", move |window, cx| tell(refused(Answered::No, cx), window, cx));
        if let Some(plan) = approval.plan {
            question = question.body(move |cx| {
                let account = this.read_with(cx, |this, _| this.shared.backend.account_of(&plan)).ok().flatten();
                // Never for a mode without checks: that one is asked for each time.
                let free = plan.choice.mode.as_deref().is_some_and(unchecked);
                let answer = always.clone();
                let always = (!free).then(|| {
                    let button = parts::small(parts::normal("always", "Always for this session"));
                    button.on_click(move |_, window, cx| {
                        tell(answer(Answered::Always, cx), window, cx);
                        window.close_dialog(cx);
                    })
                });
                let facts = drawn(&plan, account.as_ref(), free, cx);
                v_flex().gap(theme::NEAR).child(facts).child(h_flex().children(always)).into_any_element()
            });
        }
        question.open(window, cx, move |_, cx| answer(Answered::Yes, cx));
    }

    fn answer_approval(&mut self, approval: Approval, said: Answered, cx: &mut Context<Self>) -> Task<Reply<()>> {
        let backend = self.shared.backend.clone();
        let answering = cx.background_spawn(async move { backend.answer_approval(&approval, said) });
        cx.spawn(async move |this, cx| {
            let done = answering.await;
            let _ = this.update(cx, |this, _| this.refresh());
            done
        })
    }
}

/// Where the question closes at once.
fn tell(answering: Task<Reply<()>>, window: &mut Window, cx: &mut App) {
    let told = async move |cx: &mut AsyncWindowContext| {
        let Err(why) = answering.await else { return };
        let toast = Toast::new("approval", Tone::Bad, "That did not work").about(words::plainly(&why));
        let _ = cx.update(|window, cx| toast.show(window, cx));
    };
    window.spawn(cx, told).detach();
}

/// Two devices can give the same number.
fn key_of(approval: &Approval) -> (String, i64) {
    (approval.session.clone(), approval.id)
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
