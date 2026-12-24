//! Which agents this computer has, and whether follow-ups reach them.

use super::super::{Shared, icons::mark};
use super::{Note, row, section};
use crate::theme;
use agentmind_desktop::app::Prepared;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::{settings, words};
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;

const AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];

pub struct Agents {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    /// What each agent's program answered. None until it did.
    found: [Option<Result<Prepared, String>>; 2],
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

    fn check(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        cx.notify();
        let ask = AGENTS.map(|agent| {
            let backend = self.shared.backend.clone();
            cx.background_spawn(async move { backend.prepared(agent) })
        });
        let install = cx.background_spawn(async { std::env::current_exe().ok().and_then(|app| settings::install_command(&app)) });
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
        let name = words::agent(Some(agent)).unwrap_or_default();
        let state = |word: &'static str| div().text_color(cx.theme().muted_foreground).child(word).into_any_element();
        let (note, control): (Note, AnyElement) = match &self.found[ix] {
            None => (Ok("Looking for it on this computer.".into()), state("Checking")),
            Some(Ok(_)) => (Ok("Found on this computer.".into()), state("Found")),
            Some(Err(why)) => {
                let again = Button::new(("again", ix)).outline().small().label("Check again").loading(self.checking);
                (Err(why.clone().into()), again.on_click(cx.listener(|this, _, _, cx| this.check(cx))).into_any_element())
            }
        };
        let found = h_flex()
            .gap(theme::NEAR)
            .child(mark(Some(agent), cx))
            .child(row(name, note, control, cx).flex_1().min_w_0());
        let mut rows = vec![found.into_any_element()];
        if let Some(Ok(prepared)) = self.found[ix] {
            let (word, note) = match (agent, prepared) {
                (Agent::Codex, _) => ("On", "Codex takes follow-ups in sessions that were started in a terminal."),
                (_, Prepared::Ready) => ("On", "The AgentMind mod is on. A session that was open before needs /reload-plugins once."),
                (_, Prepared::ModOff) => ("Off", "The AgentMind mod is switched off in Claude Code."),
                (_, Prepared::ModMissing) => ("Off", "Claude Code takes follow-ups only through the AgentMind mod, which is not installed."),
            };
            rows.push(v_flex().child(row("Follow-ups", Ok(note.into()), state(word), cx)).children(self.steps(prepared, cx)).into_any_element());
            rows.push(row("Sessions", Ok(settings::sessions(&self.sessions, agent).into()), div(), cx).into_any_element());
        }
        section(None, rows, cx)
    }

    /// What the person can do about the mod. AgentMind never changes Claude Code's settings by itself.
    fn steps(&self, prepared: Prepared, cx: &App) -> Option<Div> {
        let command = match prepared {
            Prepared::Ready => return None,
            Prepared::ModOff => Some("claude plugin enable agentmind@agentmind"),
            Prepared::ModMissing => self.install.as_deref(),
        };
        let theme = cx.theme();
        let what = match command {
            Some(_) => "Run this command in a terminal. It changes your Claude Code settings.",
            None => "To install it, follow crates/messaging/claude-mod/README.md in the AgentMind source code. That changes your Claude Code settings.",
        };
        let code = command.map(|command| {
            h_flex()
                .gap(theme::CLOSE)
                .pl(theme::NEAR)
                .pr(theme::TIGHT)
                .py(theme::TIGHT)
                .rounded(theme::RADIUS)
                .bg(theme.background)
                .child(div().flex_1().min_w_0().font_family(theme.mono_font_family.clone()).text_size(theme::SMALL).child(command.to_string()))
                .child(Clipboard::new("copy-command").small().accessibility_label("Copy the command").tooltip("Copy").value(command.to_string()))
        });
        Some(v_flex().pb(theme::NEAR).gap(theme::CLOSE).child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(what)).children(code))
    }
}

impl Render for Agents {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w_full().gap(theme::WIDE).children([0, 1].map(|ix| self.agent(ix, cx)))
    }
}
