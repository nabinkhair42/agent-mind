//! Which agents this computer has, and whether follow-ups reach them.

use super::super::{Shared, icons::mark};
use super::{Page, card, heading, row};
use crate::theme;
use agentmind_desktop::app::AgentState;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::settings::{Standing, install_command, standing};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;

const AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];

pub struct Agents {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    /// What each agent's program answered. None until it did.
    found: [Option<AgentState>; 2],
    /// Installs the mod, when this app came with it.
    install: Option<String>,
    checking: bool,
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
        let mut this = Self { shared, sessions, found: [None, None], install: None, checking: false, _watch: watch };
        this.check(cx);
        this
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        self.sessions = sessions;
        cx.notify();
    }

    /// Asks both programs again. What they said before stays until they have answered.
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
        let install = cx.background_spawn(async { std::env::current_exe().ok().and_then(|app| install_command(&app)) });
        cx.spawn(async move |this, cx| {
            let install = install.await;
            let _ = this.update(cx, |this, _| this.install = install);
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

    fn agent(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let agent = AGENTS[ix];
        let version = match &self.found[ix] {
            Some(AgentState::Found { version, .. }) => version.clone(),
            _ => String::new(),
        };
        let version = div().text_color(cx.theme().muted_foreground).font_features(theme::numbers()).child(version);
        let name = h_flex().gap(theme::CLOSE).child(mark(Some(agent), cx)).child(words::agent(Some(agent)).unwrap_or_default()).child(version);
        let Standing { needs, line, step, command } = match &self.found[ix] {
            None => Standing { line: "Looking for it on this computer.".into(), ..Standing::default() },
            Some(found) => standing(agent, found, &self.sessions, self.install.as_deref()),
        };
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
                .bg(theme.background)
                .child(div().flex_1().min_w_0().font_family(theme.mono_font_family.clone()).text_size(theme::SMALL).child(command.clone()))
                .child(Clipboard::new(("copy", ix)).small().accessibility_label("Copy the command").tooltip("Copy").value(command))
        });
        let broken = matches!(self.found[ix], Some(AgentState::NotFound | AgentState::Failed(_)));
        let again = Button::new(("again", ix)).ghost().small().label("Check again").loading(self.checking).on_click(cx.listener(|this, _, _, cx| this.check(cx)));
        let control = h_flex().gap(theme::NEAR).children(broken.then_some(again)).children(needs);
        let mut agent = v_flex().child(row(("agent", ix), name, Ok(line.into()), control, cx));
        if step.is_some() || command.is_some() {
            let step = step.map(|step| div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(step));
            agent = agent.child(v_flex().pb(theme::APART).gap(theme::CLOSE).children(step).children(command));
        }
        card([agent.into_any_element()], cx)
    }
}

impl Render for Agents {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w_full().child(heading(Page::Agents, None)).child(v_flex().gap(theme::NEAR).children([0, 1].map(|ix| self.agent(ix, cx))))
    }
}
