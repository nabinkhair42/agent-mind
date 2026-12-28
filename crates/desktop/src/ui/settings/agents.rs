//! Which agents this computer has, and whether follow-ups reach them.

use super::super::parts::{self, Tone};
use super::super::{Shared, icons::mark};
use super::accounts::Accounts;
use super::{Page, card, heading, row, still_loading};
use crate::theme;
use agentmind_desktop::app::AgentState;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::settings::{Standing, absent, change_add_on, standing};
use agentmind_desktop::words::{self, AddOn};
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;

const AGENTS: [Agent; 9] = [
    Agent::Claude,
    Agent::Codex,
    Agent::OpenCode,
    Agent::Copilot,
    Agent::Antigravity,
    Agent::Kiro,
    Agent::Cursor,
    Agent::Grok,
    Agent::Cline,
];

const ANY_ACCOUNT: &str = "Go on with another account";

type Found = [Option<AgentState>; 9];

/// What the programs answered the last time, so that the page has it at once when it opens again.
#[derive(Default)]
struct Last(Found);

impl Global for Last {}

pub struct Agents {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    /// What each agent's program answered. None until it did.
    found: Found,
    checking: bool,
    /// Something changed while the programs were asked, so their answers can be old.
    again: bool,
    /// The add-on is being added or removed, and why that did not work the last time.
    changing: bool,
    failed: Option<String>,
    /// Sessions of Claude Code go on with whoever is signed in, because the person said so once.
    any_account: bool,
    /// Of each whose program can say whose login it has.
    accounts: Vec<(Agent, Entity<Accounts>)>,
    _watch: Subscription,
}

impl Agents {
    pub fn new(shared: Shared, sessions: Vec<Arc<Session>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The person may come back from a terminal, where they changed what this page shows.
        let watch = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.check(cx);
                this.accounts.iter().for_each(|(_, accounts)| accounts.update(cx, |accounts, cx| accounts.back(cx)));
            }
        });
        let say = AGENTS.into_iter().filter(|agent| *agent != Agent::Cline);
        let accounts = say.map(|agent| (agent, cx.new(|_| Accounts::new(shared.clone(), agent)))).collect();
        let mut this = Self {
            shared,
            sessions,
            found: cx.default_global::<Last>().0.clone(),
            checking: false,
            again: false,
            changing: false,
            failed: None,
            any_account: false,
            accounts,
            _watch: watch,
        };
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
            self.again = true;
            return;
        }
        self.checking = true;
        cx.notify();
        let backend = self.shared.backend.clone();
        let any = cx.background_spawn(async move { backend.any_claude_account() });
        let ask = AGENTS.map(|agent| {
            let backend = self.shared.backend.clone();
            cx.background_spawn(async move { backend.agent(agent) })
        });
        // Each is taken as soon as it is there, because one program can take ten seconds.
        let ask = ask.into_iter().enumerate();
        let shown: Vec<_> = ask
            .map(|(ix, answer)| {
                cx.spawn(async move |this, cx| {
                    let answer = answer.await;
                    // Also when the page has closed in between.
                    cx.update(|cx| cx.default_global::<Last>().0[ix] = Some(answer.clone()));
                    let _ = this.update(cx, |this: &mut Self, cx| {
                        let accounts = this.accounts.iter().find(|(of, _)| *of == AGENTS[ix]);
                        if let (AgentState::Found { .. }, Some((_, accounts))) = (&answer, accounts) {
                            accounts.update(cx, |accounts, cx| accounts.look(cx));
                        }
                        this.found[ix] = Some(answer);
                        cx.notify();
                    });
                })
            })
            .collect();
        cx.spawn(async move |this, cx| {
            let any = any.await;
            let _ = this.update(cx, |this, cx| {
                this.any_account = any;
                cx.notify();
            });
            for one in shown {
                one.await;
            }
            let _ = this.update(cx, |this, cx| {
                this.checking = false;
                if std::mem::take(&mut this.again) {
                    this.check(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_to_remove(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let this = this.clone();
            let about = "Follow-ups then wait until a Claude Code session is closed. You can add it again.";
            parts::asking_to_lose(alert, "Remove the add-on?", about, "Remove", cx).on_ok(move |_, _, cx| {
                let _ = this.update(cx, |this, cx| this.change(AddOn::Remove, cx));
                true
            })
        });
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

    fn ask_for_account(&mut self, cx: &mut Context<Self>) {
        self.any_account = false;
        cx.notify();
        let backend = self.shared.backend.clone();
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move { backend.set_any_claude_account(false) }).await;
            let _ = this.update(cx, |this, cx| {
                this.failed = done.err();
                this.check(cx);
            });
        })
        .detach();
    }

    fn again(&self, ix: usize, cx: &mut Context<Self>) -> Button {
        parts::starts(
            parts::small(parts::normal(("again", ix), "Check again")),
            assets::IconName::RefreshCw,
            self.checking,
        )
        .on_click(cx.listener(|this, _, _, cx| this.check(cx)))
    }

    fn agent(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let agent = AGENTS[ix];
        let version = match &self.found[ix] {
            Some(AgentState::Found { version, .. }) => version.clone(),
            _ => String::new(),
        };
        let version = div().text_color(cx.theme().muted_foreground).font_features(theme::numbers()).child(version);
        let name = named(agent, cx).child(version);
        let Standing { needs, line, step, command, add_on } =
            self.found[ix].as_ref().map(|found| standing(agent, found, &self.sessions)).unwrap_or_else(waiting);
        let broken = needs.is_some() && matches!(self.found[ix], Some(AgentState::NotFound | AgentState::Failed(_)));
        let theme = cx.theme();
        let needs = needs.map(|needs| parts::badge(Tone::You, needs, cx));
        let command = command.map(|command| {
            h_flex()
                .gap(theme::CLOSE)
                .pl(theme::NEAR)
                .pr(theme::TIGHT)
                .py(theme::TIGHT)
                .rounded(theme::RADIUS)
                .bg(theme.muted)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme::SMALL)
                        .child(command.clone()),
                )
                .child(
                    Clipboard::new(("copy", ix))
                        .small()
                        .accessibility_label("Copy the command")
                        .tooltip("Copy")
                        .value(command),
                )
        });
        let state = h_flex().flex_none().gap(theme::NEAR).children(broken.then(|| self.again(ix, cx))).children(needs);
        let line = div().id(("agent", ix)).role(Role::Status).child(line);
        let step = step.map(|step| div().text_color(cx.theme().muted_foreground).child(step));
        let add_on = add_on.map(|change| {
            let icon = if change == AddOn::Remove { IconName::Close } else { IconName::Plus };
            let button = parts::starts(parts::small(parts::normal("add-on", change.name())), icon, self.changing);
            button
                .on_click(cx.listener(move |this, _, window, cx| {
                    if change == AddOn::Remove { this.ask_to_remove(window, cx) } else { this.change(change, cx) }
                }))
                .flex_none()
        });
        let failed = self.failed.clone().filter(|_| agent == Agent::Claude);
        let failed = failed
            .map(|why| div().id("add-on-error").role(Role::Alert).text_color(theme::danger(cx.theme())).child(why));
        let text = v_flex().flex_1().min_w(theme::SETTING).gap(theme::CLOSE).child(line).children(step);
        let said = v_flex()
            .py(theme::NEAR)
            .gap(theme::CLOSE)
            .child(h_flex().flex_wrap().gap_x(theme::APART).gap_y(theme::NEAR).child(text).children(add_on))
            .children(command)
            .children(failed);
        // Only the question in a session switches it on.
        let any = (agent == Agent::Claude && self.any_account).then(|| {
            let switch = Switch::new("any-account")
                .accessibility_label(ANY_ACCOUNT)
                .checked(true)
                .on_click(cx.listener(|this, _, _, cx| this.ask_for_account(cx)));
            let note =
                "Sessions of another Claude account go on with the one you are signed in with, without a question.";
            row("any-account-note", ANY_ACCOUNT, Ok(note.into()), switch, cx).into_any_element()
        });
        // Without its program nobody can sign in. It mostly is there, so the panel has its height from the start.
        let found = matches!(self.found[ix], None | Some(AgentState::Found { .. }));
        let accounts = self.accounts.iter().find(|(of, _)| *of == agent && found);
        let accounts = accounts.map(|(_, accounts)| accounts.clone().into_any_element());
        let rows = std::iter::once(said.into_any_element()).chain(accounts).chain(any);
        card(name, Some(state.into_any_element()), rows, None, cx)
    }
}

/// Until the program has answered.
fn waiting() -> Standing {
    Standing { line: "Looking".into(), ..Standing::default() }
}

fn named(agent: Agent, cx: &App) -> Div {
    h_flex().gap(theme::CLOSE).child(mark(Some(agent), cx)).child(words::agent(Some(agent)).unwrap_or_default())
}

impl Render for Agents {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mut here, mut others) = (Vec::new(), Vec::new());
        // One with sessions here has a panel whatever its program answers. The first that may have none keeps those below it
        // waiting, so none jumps from one place to another.
        let sure = |(ix, state): &(usize, &Option<AgentState>)| {
            state.is_some() || !absent(AGENTS[*ix], &AgentState::NotFound, &self.sessions)
        };
        for (ix, state) in self.found.iter().enumerate().take_while(sure) {
            if state.as_ref().is_some_and(|state| absent(AGENTS[ix], state, &self.sessions)) {
                others.push(named(AGENTS[ix], cx).py(theme::CLOSE).into_any_element());
            } else {
                here.push(self.agent(ix, cx));
            }
        }
        let last = if self.found.contains(&None) {
            Some(card(
                "Providers",
                None,
                [still_loading("agents", "Looking for providers on this device", window, cx)],
                None,
                cx,
            ))
        } else {
            let foot = "An agent moves up once its command works in a terminal, or once it has a session here.";
            (!others.is_empty()).then(|| {
                card(
                    "Not found on this device",
                    Some(self.again(AGENTS.len(), cx).into_any_element()),
                    others,
                    Some(foot),
                    cx,
                )
            })
        };
        v_flex()
            .w_full()
            .child(heading(Page::Agents, cx))
            .child(v_flex().gap(theme::NEAR).children(here).children(last))
            .child(
                div()
                    .pt(theme::NEAR)
                    .px(theme::NEAR)
                    .text_size(theme::SMALL)
                    .text_color(cx.theme().muted_foreground)
                    .child("Only Claude Code and Codex can have two accounts here at the same time."),
            )
    }
}
