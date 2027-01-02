use super::super::parts::{self, Tone};
use super::super::popup::{Item, Opens, Row};
use super::super::{Shared, icons::mark};
use super::accounts::Accounts;
use super::{Page, card, finish, heading, row, still_loading};
use crate::theme;
use agentmind_desktop::app::AgentState;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::settings::{Standing, absent, change_add_on, standing, version_text};
use agentmind_desktop::words::{self, AddOn};
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;

const ANY_ACCOUNT: &str = "Go on with another account";

type Found = [Option<AgentState>; 9];
type Newest = [Option<String>; 9];

/// What the programs and their makers answered the last time, for when the page opens again.
#[derive(Default)]
struct Last(Found, Newest);

impl Global for Last {}

pub struct Agents {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    /// What each agent's program answered. None until it did.
    found: Found,
    /// The newest version of each, where its maker says.
    newest: Newest,
    checking: bool,
    /// Something changed while the programs were asked, so their answers can be old.
    again: bool,
    /// The add-on is being added or removed, and why that did not work the last time.
    changing: bool,
    failed: Option<String>,
    /// The person said so once: sessions of Claude Code go on with whoever is signed in.
    any_account: bool,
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
        let accounts =
            Agent::ALL.into_iter().map(|agent| (agent, cx.new(|_| Accounts::new(shared.clone(), agent)))).collect();
        let mut this = Self {
            shared,
            sessions,
            found: cx.default_global::<Last>().0.clone(),
            newest: cx.default_global::<Last>().1.clone(),
            checking: false,
            again: false,
            changing: false,
            failed: None,
            any_account: false,
            accounts,
            _watch: watch,
        };
        this.check(cx);
        this.ask_makers(cx);
        this
    }

    /// Once each time the page opens, and not at all while updates of AgentMind are off.
    fn ask_makers(&self, cx: &mut Context<Self>) {
        if !self.shared.layout.get().updates {
            return;
        }
        for (ix, agent) in Agent::ALL.into_iter().enumerate() {
            let backend = self.shared.backend.clone();
            let newest = cx.background_spawn(async move { backend.newest_agent(agent) });
            cx.spawn(async move |this, cx| {
                let newest = newest.await;
                cx.update(|cx| cx.default_global::<Last>().1[ix] = newest.clone());
                let _ = this.update(cx, |this: &mut Self, cx| {
                    this.newest[ix] = newest;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        self.sessions = sessions;
        cx.notify();
    }

    /// What the programs said before stays until they have answered.
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            self.again = true;
            return;
        }
        self.checking = true;
        cx.notify();
        let backend = self.shared.backend.clone();
        let any = cx.background_spawn(async move { backend.any_claude_account() });
        let ask = Agent::ALL.map(|agent| {
            let backend = self.shared.backend.clone();
            cx.background_spawn(async move { backend.agent(agent) })
        });
        // One program can take ten seconds.
        let ask = ask.into_iter().enumerate();
        let shown: Vec<_> = ask
            .map(|(ix, answer)| {
                cx.spawn(async move |this, cx| {
                    let answer = answer.await;
                    // Also when the page has closed in between.
                    cx.update(|cx| cx.default_global::<Last>().0[ix] = Some(answer.clone()));
                    let _ = this.update(cx, |this: &mut Self, cx| {
                        let accounts = this.accounts.iter().find(|(of, _)| *of == Agent::ALL[ix]);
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
        let about = "Follow-ups then wait until a Claude Code session is closed. You can add it again here.";
        parts::asking_to_lose("Remove the add-on?", about, "Remove add-on").open(window, cx, move |_, cx| {
            this.update(cx, |this, cx| {
                this.changing = true;
                cx.notify();
                let backend = this.shared.backend.clone();
                let removing = cx.background_spawn(async move { change_add_on(&backend, AddOn::Remove) });
                cx.spawn(async move |this, cx| {
                    let done = removing.await;
                    let _ = this.update(cx, |this, cx| {
                        this.changing = false;
                        this.check(cx);
                    });
                    done
                })
            })
            .unwrap_or_else(|_| Task::ready(Ok(())))
        });
    }

    fn change(&mut self, change: AddOn, window: &mut Window, cx: &mut Context<Self>) {
        (self.changing, self.failed) = (true, None);
        cx.notify();
        let backend = self.shared.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let failed = cx.background_spawn(async move { change_add_on(&backend, change) }).await.err();
            finish(&this, failed.clone(), cx, |this, _, cx| {
                (this.changing, this.failed) = (false, failed);
                this.check(cx);
            });
        })
        .detach();
    }

    fn ask_for_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.any_account = false;
        cx.notify();
        let backend = self.shared.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let failed = cx.background_spawn(async move { backend.set_any_claude_account(false) }).await.err();
            finish(&this, failed.clone(), cx, |this, _, cx| {
                this.failed = failed;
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
        let agent = Agent::ALL[ix];
        let version = match &self.found[ix] {
            Some(AgentState::Found { version, .. }) => version_text(version, self.newest[ix].as_deref()),
            _ => String::new(),
        };
        let version = div().text_color(cx.theme().muted_foreground).font_features(theme::numbers()).child(version);
        let name = named(agent, cx).child(version);
        let Standing { needs, line, step, command, add_on } =
            self.found[ix].as_ref().map(|found| standing(agent, found, &self.sessions)).unwrap_or_default();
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
        // Without its program nobody can sign in. It mostly is there, so the panel has its height from the start.
        let found = matches!(self.found[ix], None | Some(AgentState::Found { .. }));
        let accounts = self.accounts.iter().find(|(of, _)| *of == agent && found).map(|(_, accounts)| accounts.clone());
        let add = accounts.as_ref().map(|accounts| Accounts::add_button(accounts, cx));
        let more = (add_on == Some(AddOn::Remove)).then(|| {
            let rows = |this: &Entity<Self>, _: &mut App| {
                let this = this.clone();
                let remove =
                    move |window: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.ask_to_remove(window, cx));
                vec![Row::Item(Item {
                    loses: true,
                    ..Item::new(AddOn::Remove.name(), assets::IconName::Trash, remove)
                })]
            };
            let button = parts::icon("add-on-more", assets::IconName::Ellipsis, "More for Claude Code");
            let button = button.size(theme::SMALL_BUTTON).loading(self.changing);
            Opens::new("add-on-more", "Claude Code", &cx.entity(), rows, button).anchor(Anchor::TopRight)
        });
        // In the middle above the larger ones of the rows.
        let aside = (theme::BUTTON - theme::SMALL_BUTTON) / 2.;
        let buttons = h_flex().mr(aside).gap(theme::TIGHT).children(add).children(more);
        let state = h_flex()
            .flex_none()
            .gap(theme::NEAR)
            .children(broken.then(|| self.again(ix, cx)))
            .children(needs)
            .child(buttons);
        // Copilot can be in VS Code alone, and that login is not known.
        let line = if line.is_empty() && accounts.is_none() { "Ready".into() } else { line };
        let well = line.is_empty();
        let line = div().id(("agent", ix)).role(Role::Status).child(line);
        let step = step.map(|step| div().text_color(cx.theme().muted_foreground).child(step));
        let add_on = add_on.filter(|change| *change != AddOn::Remove).map(|change| {
            let button = parts::small(parts::normal("add-on", change.name()));
            parts::starts(button, IconName::Plus, self.changing)
                .on_click(cx.listener(move |this, _, window, cx| this.change(change, window, cx)))
                .flex_none()
        });
        let failed = self.failed.clone().filter(|_| agent == Agent::Claude);
        let failed = failed
            .map(|why| div().id("add-on-error").role(Role::Alert).text_color(theme::danger(cx.theme())).child(why));
        let text = v_flex().flex_1().min_w(theme::SETTING).gap(theme::CLOSE).child(line).children(step);
        let said = (!well || failed.is_some()).then(|| {
            v_flex()
                .py(theme::NEAR)
                .gap(theme::CLOSE)
                .child(h_flex().flex_wrap().gap_x(theme::APART).gap_y(theme::NEAR).child(text).children(add_on))
                .children(command)
                .children(failed)
        });
        // Only the question in a session switches it on.
        let any = (agent == Agent::Claude && self.any_account).then(|| {
            let switch = Switch::new("any-account")
                .accessibility_label(ANY_ACCOUNT)
                .checked(true)
                .on_click(cx.listener(|this, _, window, cx| this.ask_for_account(window, cx)));
            let note = "Sessions of another Claude account go on without a question.";
            row("any-account-note", ANY_ACCOUNT, Ok(note.into()), switch, cx).into_any_element()
        });
        let accounts = accounts.map(|accounts| accounts.into_any_element());
        let rows = said.map(|said| said.into_any_element()).into_iter().chain(accounts).chain(any);
        card(name, Some(state.into_any_element()), rows, None, cx)
    }
}

pub(super) fn named(agent: Agent, cx: &App) -> Div {
    h_flex().gap(theme::CLOSE).child(mark(Some(agent), cx)).child(words::agent(Some(agent)).unwrap_or_default())
}

impl Render for Agents {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mut here, mut others) = (Vec::new(), Vec::new());
        // One with sessions here has a panel whatever its program answers. The first that may have none keeps those
        // below it waiting, so none jumps from one place to another.
        let sure = |(ix, state): &(usize, &Option<AgentState>)| {
            state.is_some() || !absent(Agent::ALL[*ix], &AgentState::NotFound, &self.sessions)
        };
        for (ix, state) in self.found.iter().enumerate().take_while(sure) {
            if state.as_ref().is_some_and(|state| absent(Agent::ALL[ix], state, &self.sessions)) {
                others.push(named(Agent::ALL[ix], cx).py(theme::CLOSE).into_any_element());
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
            (!others.is_empty()).then(|| {
                card(
                    "Not found on this device",
                    Some(self.again(Agent::ALL.len(), cx).into_any_element()),
                    others,
                    None,
                    cx,
                )
            })
        };
        v_flex().w_full().child(heading(Page::Agents)).child(v_flex().gap(theme::NEAR).children(here).children(last))
    }
}
