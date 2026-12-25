//! Which agents this computer has, and whether follow-ups reach them.

use super::super::{Shared, icons::mark};
use super::{Page, card, heading, quiet_button};
use crate::theme;
use agentmind_desktop::app::AgentState;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::settings::{Standing, absent, change_add_on, standing};
use agentmind_desktop::words::{self, AddOn};
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;

const AGENTS: [Agent; 6] = [Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Copilot, Agent::Antigravity, Agent::Kiro];

pub struct Agents {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    /// What each agent's program answered. None until it did.
    found: [Option<AgentState>; 6],
    checking: bool,
    /// The add-on is being added or removed, and why that did not work the last time.
    changing: bool,
    failed: Option<String>,
    _watch: Subscription,
}

impl Agents {
    pub fn new(shared: Shared, sessions: Vec<Arc<Session>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The person may come back from a terminal, where they changed what this page shows.
        let watch = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.check(cx);
            }
        });
        let mut this = Self { shared, sessions, found: Default::default(), checking: false, changing: false, failed: None, _watch: watch };
        this.check(cx);
        this
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        self.sessions = sessions;
        cx.notify();
    }

    /// Asks all programs again. What they said before stays until they have answered.
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        cx.notify();
        let ask = AGENTS.map(|agent| {
            let backend = self.shared.backend.clone();
            cx.background_spawn(async move { backend.agent(agent) })
        });
        cx.spawn(async move |this, cx| {
            for (ix, answer) in ask.into_iter().enumerate() {
                let answer = answer.await;
                let _ = this.update(cx, |this, cx| {
                    this.found[ix] = Some(answer);
                    cx.notify();
                });
            }
            let _ = this.update(cx, |this, cx| {
                this.checking = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn change(&mut self, change: AddOn, cx: &mut Context<Self>) {
        (self.changing, self.failed) = (true, None);
        cx.notify();
        let backend = self.shared.backend.clone();
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move { change_add_on(&backend, change) }).await;
            let _ = this.update(cx, |this, cx| {
                (this.changing, this.failed) = (false, done.err());
                this.check(cx);
            });
        })
        .detach();
    }

    fn again(&self, ix: usize, cx: &mut Context<Self>) -> Button {
        quiet_button(("again", ix), "Check again", cx).xsmall().px(theme::CLOSE).loading(self.checking).on_click(cx.listener(|this, _, _, cx| this.check(cx)))
    }

    fn agent(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let agent = AGENTS[ix];
        let version = match &self.found[ix] {
            Some(AgentState::Found { version, .. }) => version.clone(),
            _ => String::new(),
        };
        let version = div().text_color(cx.theme().muted_foreground).font_features(theme::numbers()).child(version);
        let name = named(agent, cx).child(version);
        let Standing { needs, line, step, command, add_on } = self.found[ix].as_ref().map(|found| standing(agent, found, &self.sessions)).unwrap_or_default();
        let broken = needs.is_some() && matches!(self.found[ix], Some(AgentState::NotFound | AgentState::Failed(_)));
        let theme = cx.theme();
        let needs = needs.map(|needs| {
            h_flex().gap(theme::CLOSE).child(div().size(theme::DOT).rounded_full().bg(theme.link)).child(needs)
        });
        let command = command.map(|command| {
            h_flex()
                .gap(theme::CLOSE)
                .pl(theme::NEAR)
                .pr(theme::TIGHT)
                .py(theme::TIGHT)
                .rounded(theme::RADIUS)
                .bg(theme.muted)
                .child(div().flex_1().min_w_0().font_family(theme.mono_font_family.clone()).text_size(theme::SMALL).child(command.clone()))
                .child(Clipboard::new(("copy", ix)).small().accessibility_label("Copy the command").tooltip("Copy").value(command))
        });
        let state = h_flex().flex_none().gap(theme::NEAR).children(broken.then(|| self.again(ix, cx))).children(needs);
        let line = div().id(("agent", ix)).role(Role::Status).child(line);
        let step = step.map(|step| div().text_color(cx.theme().muted_foreground).child(step));
        let add_on = add_on.map(|change| {
            let words = match (self.changing, change) {
                (true, AddOn::Remove) => "Removing it…",
                (true, AddOn::Add) => "Adding it…",
                _ => change.name(),
            };
            let button = quiet_button("add-on", words, cx).small().disabled(self.changing);
            h_flex().child(button.on_click(cx.listener(move |this, _, _, cx| this.change(change, cx))))
        });
        let failed = self.failed.clone().filter(|_| agent == Agent::Claude);
        let failed = failed.map(|why| div().id("add-on-error").role(Role::Alert).text_color(theme::danger(cx.theme())).child(why));
        let said = v_flex().py(theme::NEAR).gap(theme::CLOSE).child(line).children(step).children(command).children(failed).children(add_on);
        card(name, Some(state.into_any_element()), [said.into_any_element()], None, cx)
    }
}

fn named(agent: Agent, cx: &App) -> Div {
    h_flex().gap(theme::CLOSE).child(mark(Some(agent), cx)).child(words::agent(Some(agent)).unwrap_or_default())
}

impl Render for Agents {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mut here, mut others) = (Vec::new(), Vec::new());
        for (ix, state) in self.found.iter().enumerate() {
            match state {
                Some(state) if !absent(AGENTS[ix], state, &self.sessions) => here.push(self.agent(ix, cx)),
                Some(_) => others.push(named(AGENTS[ix], cx).py(theme::CLOSE).into_any_element()),
                None => {}
            }
        }
        // Those who have not answered yet have no panel, so none jumps from one place to another.
        let last = if self.found.contains(&None) {
            let looking = div().id("looking").role(Role::Status).py(theme::NEAR).child("Looking for agents on this computer.");
            Some(card("Agents", None, [looking.into_any_element()], None, cx))
        } else {
            let foot = "An agent moves up once its command works in a terminal, or once it has a session here.";
            (!others.is_empty()).then(|| card("Not found on this computer", Some(self.again(AGENTS.len(), cx).into_any_element()), others, Some(foot), cx))
        };
        v_flex().w_full().child(heading(Page::Agents, cx)).child(v_flex().gap(theme::NEAR).children(here).children(last))
    }
}
