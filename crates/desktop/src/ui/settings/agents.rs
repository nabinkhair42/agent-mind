use super::super::parts::{self, Tone};
use super::super::popup::{Item, Opens, Row};
use super::super::{Shared, icons::mark};
use super::accounts::Accounts;
use super::{Page, card, finish, heading, row, still_loading};
use crate::theme;
use agentmind_desktop::app::{AgentState, HowToUpdate};
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::settings::{
    Doing, Offer, Standing, absent, asked_of_makers, change_add_on, in_the_way, offer, older_note, opened, said,
    settle, standing, update_state, version_text, window_state,
};
use agentmind_desktop::update::ProviderUpdate;
use agentmind_desktop::words::{self, AddOn};
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const ANY_ACCOUNT: &str = "Go on with another account";

type Found = [Option<AgentState>; 9];
type Newest = [Option<String>; 9];

/// What the programs and their makers answered the last time, how each is updated, and its update. Kept for when the
/// page opens again, and the same for the window for updates.
#[derive(Default)]
struct Last(Found, Newest, [Option<HowToUpdate>; 9], [Doing; 9], [Option<(String, String)>; 9]);

impl Global for Last {}

pub struct Agents {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    /// What each agent's program answered. None until it did.
    found: Found,
    /// The newest version of each, where its maker says.
    newest: Newest,
    checking: bool,
    /// The agent whose update failed and shows what its command printed.
    said: Option<usize>,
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
            said: None,
            again: false,
            changing: false,
            failed: None,
            any_account: false,
            accounts,
            _watch: watch,
        };
        let last = cx.default_global::<Last>();
        last.3 = last.3.each_ref().map(opened);
        this.check(cx);
        this.ask_makers(cx);
        this
    }

    /// Once each time the page opens. While updates of AgentMind are off, npm is not asked, and every button checks.
    fn ask_makers(&self, cx: &mut Context<Self>) {
        let npm = self.shared.layout.get().updates;
        for (ix, agent) in Agent::ALL.into_iter().enumerate() {
            let backend = self.shared.backend.clone();
            let newest = cx.background_spawn(async move {
                let (newest, how) =
                    asked_of_makers(npm, || backend.newest_agent(agent), || backend.how_to_update(agent));
                (newest, how, backend.older_copy(agent))
            });
            cx.spawn(async move |this, cx| {
                let (newest, how, older) = newest.await;
                cx.update(|cx| {
                    let last = cx.default_global::<Last>();
                    (last.1[ix], last.2[ix], last.4[ix]) = (newest.clone(), Some(how), older);
                });
                let _ = this.update(cx, |this: &mut Self, cx| {
                    this.newest[ix] = newest;
                    fill_updates(&this.shared, cx);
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
                        fill_updates(&this.shared, cx);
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

    /// The button of its update, what it offers, and how far it is.
    fn update(&self, ix: usize, cx: &mut Context<Self>) -> (Option<Button>, Offer, Doing) {
        let (offer, doing) = offered(ix, &self.sessions, cx);
        let running = doing == Doing::Updating;
        let runs = match (&offer, self.how(ix, cx)) {
            (Offer::Update(command), _) => Some(("Update", command.clone())),
            (Offer::Check(command), _) => Some(("Check for update", command.clone())),
            (Offer::Waits(_), Some(HowToUpdate::Runs(step))) => Some(("Update", step.shown())),
            _ => None,
        };
        let button = runs.map(|(label, runs)| {
            let sessions = self.sessions.clone();
            let shared = self.shared.clone();
            parts::starts(parts::small(parts::normal(("update", ix), label)), IconName::ArrowDown, running)
                .disabled(matches!(offer, Offer::Waits(_)) || updating(cx))
                .tooltip(format!("Runs {runs}"))
                .on_click(move |_, _, cx| update_provider(&shared, Agent::ALL[ix], &sessions, cx))
        });
        (button.filter(|_| !matches!(doing, Doing::Ran { .. })), offer, doing)
    }

    fn how(&self, ix: usize, cx: &App) -> Option<HowToUpdate> {
        cx.try_global::<Last>()?.2[ix].clone()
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
        let (update, offer, doing) = self.update(ix, cx);
        let version = match &self.found[ix] {
            Some(AgentState::Found { version, .. }) => version_text(version, self.newest[ix].as_deref()),
            _ => String::new(),
        };
        let mut version = div()
            .id(("version", ix))
            .text_color(cx.theme().muted_foreground)
            .font_features(theme::numbers())
            .child(version);
        if let Offer::Note(why) = offer {
            version = version.tooltip(move |window, cx| Tooltip::new(why).build(window, cx));
        }
        let name = named(agent, cx).child(version);
        let Standing { needs, line, step, command, add_on } = self.found[ix]
            .as_ref()
            .map(|found| standing(agent, found, &self.sessions).by_button(&offer))
            .unwrap_or_default();
        let broken = needs.is_some() && matches!(self.found[ix], Some(AgentState::NotFound | AgentState::Failed(_)));
        let theme = cx.theme();
        let needs = needs.map(|needs| parts::badge(Tone::You, needs, cx));
        let failed_update = match &doing {
            Doing::Failed { failed, .. } => Some(failed.clone()),
            _ => None,
        };
        let printed = said(&doing).map(str::to_string);
        let by_hand = match &offer {
            Offer::Command(command) => Some(command.clone()),
            _ => failed_update.as_ref().and_then(|failed| failed.command.clone()),
        };
        let command_block = |id: &'static str, command: String, theme: &gpui_kit::component::Theme| {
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
                    Clipboard::new((id, ix))
                        .small()
                        .accessibility_label("Copy the command")
                        .tooltip("Copy")
                        .value(command),
                )
        };
        let command = command.map(|command| command_block("copy", command, theme));
        let update_command = by_hand.map(|command| command_block("copy-update", command, theme));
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
        let buttons = h_flex().mr(aside).gap(theme::TIGHT).children(update).children(add).children(more);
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
        let state_of_update = update_state(&doing, &offer).map(|(state, bad)| {
            let show = printed.as_ref().map(|_| {
                let open = self.said == Some(ix);
                parts::small(parts::quiet(("said", ix), if open { "Hide what it said" } else { "Show what it said" }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.said = if this.said == Some(ix) { None } else { Some(ix) };
                        cx.notify();
                    }))
            });
            let color = if bad { theme::danger(cx.theme()) } else { cx.theme().muted_foreground };
            let state = div().id(("update-state", ix)).role(Role::Status).text_color(color).child(state);
            h_flex().flex_wrap().gap_x(theme::APART).child(state).children(show)
        });
        let said_text = printed.filter(|_| self.said == Some(ix)).map(|printed| {
            div()
                .id(("update-said", ix))
                .max_h(px(240.))
                .overflow_y_scroll()
                .p(theme::NEAR)
                .rounded(theme::RADIUS)
                .bg(cx.theme().muted)
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(theme::SMALL)
                .child(printed)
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
        let older = cx.try_global::<Last>().and_then(|last| last.4[ix].as_ref().map(older_note)).map(|note| {
            div()
                .id("older-copy")
                .text_color(cx.theme().muted_foreground)
                .text_size(theme::SMALL)
                .child(note)
                .test_support()
        });
        let updating = (state_of_update.is_some() || update_command.is_some() || older.is_some()).then(|| {
            v_flex()
                .py(theme::NEAR)
                .gap(theme::CLOSE)
                .children(state_of_update)
                .children(older)
                .children(update_command)
                .children(said_text)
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
        let rows = said.map(|said| said.into_any_element()).into_iter();
        let rows = rows.chain(updating.map(|updating| updating.into_any_element())).chain(accounts).chain(any);
        card(name, Some(state.into_any_element()), rows, None, cx)
    }
}

/// What the row of the agent at `ix` offers, and its update, from what the page Providers knows.
fn offered(ix: usize, sessions: &[Arc<Session>], cx: &App) -> (Offer, Doing) {
    let Some(last) = cx.try_global::<Last>() else { return (Offer::Nothing, Doing::Nothing) };
    let Some(AgentState::Found { version, .. }) = &last.0[ix] else { return (Offer::Nothing, last.3[ix].clone()) };
    let newest = last.1[ix].as_deref();
    let offered = offer(version, newest, last.2[ix].as_ref(), in_the_way(Agent::ALL[ix], sessions).0);
    (offered, settle(&last.3[ix], version, newest))
}

/// What the update of `agent` is doing, for the row of a session that waits for it.
pub fn doing_of(agent: Agent, cx: &App) -> Doing {
    let ix = Agent::ALL.iter().position(|one| *one == agent).unwrap_or_default();
    cx.try_global::<Last>().map(|last| last.3[ix].clone()).unwrap_or_default()
}

/// The command that only the person can run for the update of `agent`, where what the page knows says so.
pub fn by_hand(agent: Agent, cx: &App) -> Option<String> {
    let ix = Agent::ALL.iter().position(|one| *one == agent)?;
    match cx.try_global::<Last>()?.2[ix].as_ref()? {
        HowToUpdate::ByHand(command) => Some(command.clone()),
        _ => None,
    }
}

fn updating(cx: &App) -> bool {
    cx.try_global::<Last>().is_some_and(|last| last.3.contains(&Doing::Updating))
}

/// A provider with an update: the same offer and the same click as on the page Providers.
pub struct ProviderRow {
    pub agent: Agent,
    pub from: String,
    pub to: String,
    pub offer: Offer,
}

pub fn provider_rows(sessions: &[Arc<Session>], cx: &App) -> Vec<ProviderRow> {
    let Some(last) = cx.try_global::<Last>() else { return Vec::new() };
    let rows = Agent::ALL.into_iter().enumerate().filter_map(|(ix, agent)| {
        let Some(AgentState::Found { version, .. }) = &last.0[ix] else { return None };
        let (offer, doing) = offered(ix, sessions, cx);
        let to = match &doing {
            Doing::Ran { to, .. } => to.clone(),
            _ => last.1[ix].clone()?,
        };
        (offer != Offer::Nothing || doing != Doing::Nothing).then(|| ProviderRow {
            agent,
            from: version.clone(),
            to,
            offer,
        })
    });
    rows.collect()
}

/// What a click on Update does, here and in the window for updates. Only one at a time, and never while a session of
/// the agent works.
pub fn update_provider(shared: &Shared, agent: Agent, sessions: &[Arc<Session>], cx: &mut App) {
    let ix = Agent::ALL.iter().position(|one| *one == agent).unwrap_or_default();
    let resting = in_the_way(agent, sessions).1;
    if matches!(offered(ix, sessions, cx).0, Offer::Waits(_)) || updating(cx) {
        return;
    }
    cx.default_global::<Last>().3[ix] = Doing::Updating;
    fill_updates(shared, cx);
    cx.refresh_windows();
    let backend = shared.backend.clone();
    let done = cx.background_spawn(async move { backend.update_agent(agent, &resting) });
    let shared = shared.clone();
    cx.spawn(async move |cx| {
        let done = done.await;
        cx.update(|cx| {
            let last = cx.default_global::<Last>();
            last.3[ix] = match (done, &mut last.0[ix]) {
                (Ok(ran), Some(AgentState::Found { version, .. })) => {
                    let from = std::mem::replace(version, ran.version.clone());
                    Doing::Ran { from, to: ran.version, newest: last.1[ix].clone(), said: ran.said }
                }
                (Ok(ran), _) => {
                    Doing::Ran { from: String::new(), to: ran.version, newest: last.1[ix].clone(), said: ran.said }
                }
                (Err(failed), found) => {
                    let at = match found {
                        Some(AgentState::Found { version, .. }) => version.clone(),
                        _ => String::new(),
                    };
                    Doing::Failed { failed, at }
                }
            };
            fill_updates(&shared, cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

/// The list Providers of the window for updates, from the rows above: only those whose click does something or that
/// are on their way. Also each time the sessions change, because they decide whether an update waits.
pub fn fill_updates(shared: &Shared, cx: &mut App) {
    let sessions = shared.sessions.borrow().clone();
    let rows = provider_rows(&sessions, cx).into_iter().filter_map(|row| {
        let (_, doing) = offered(Agent::ALL.iter().position(|one| *one == row.agent)?, &sessions, cx);
        let state = window_state(&doing, &row.offer)?;
        let shared = shared.clone();
        let agent = row.agent;
        let update = Rc::new(move |cx: &mut App| {
            let sessions = shared.sessions.borrow().clone();
            update_provider(&shared, agent, &sessions, cx);
        });
        Some(ProviderUpdate { agent, from: row.from, to: row.to, state, update })
    });
    let rows: Vec<_> = rows.collect();
    let shown = |rows: &[ProviderUpdate]| {
        rows.iter().map(|row| (row.agent, row.from.clone(), row.to.clone(), row.state.clone())).collect::<Vec<_>>()
    };
    shared.updates.update(cx, |updates, cx| {
        if shown(&updates.providers) != shown(&rows) {
            updates.providers = rows;
            cx.notify();
        }
    });
}

/// Asks the programs and their makers without the page, so that the button for updates knows: first when the question
/// about the import was answered, then every six hours, and never while updates are off.
pub fn keep_looking(shared: Shared, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut wait = Duration::from_secs(20);
        loop {
            cx.background_executor().timer(wait).await;
            wait = Duration::from_secs(60);
            if shared.held.get() || !shared.layout.get().updates {
                continue;
            }
            let asked = Agent::ALL.map(|agent| {
                let backend = shared.backend.clone();
                cx.background_executor().spawn(async move {
                    (
                        backend.agent(agent),
                        backend.newest_agent(agent),
                        backend.how_to_update(agent),
                        backend.older_copy(agent),
                    )
                })
            });
            for (ix, asked) in asked.into_iter().enumerate() {
                let (state, newest, how, older) = asked.await;
                cx.update(|cx| {
                    let last = cx.default_global::<Last>();
                    (last.0[ix], last.1[ix], last.2[ix], last.4[ix]) = (Some(state), newest, Some(how), older);
                });
            }
            cx.update(|cx| fill_updates(&shared, cx));
            wait = Duration::from_secs(6 * 60 * 60);
        }
    })
    .detach();
}

pub(super) fn named(agent: Agent, cx: &App) -> Div {
    h_flex().gap(theme::CLOSE).child(mark(Some(agent), cx)).child(words::agent(Some(agent)).unwrap_or_default())
}

impl Render for Agents {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // An update from the window for updates changes these too.
        if let Some(last) = cx.try_global::<Last>() {
            (self.found, self.newest) = (last.0.clone(), last.1.clone());
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind_desktop::app::FollowUps;
    use gpui_kit::test::TestWindowExt as _;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn the_card_of_an_agent_says_quietly_where_an_older_copy_lies(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-older-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(|window, cx| Agents::new(shared, Vec::new(), window, cx));
        cx.run_until_parked();
        cx.update(|window, _| assert!(window.find_all("older-copy").is_empty()));
        cx.update(|_, cx| {
            let codex = Agent::ALL.iter().position(|agent| *agent == Agent::Codex).unwrap();
            let last = cx.default_global::<Last>();
            last.0[codex] = Some(AgentState::Found { version: "0.170.0".into(), follow_ups: FollowUps::Ready });
            last.4[codex] = Some(("0.146.1".into(), "~/.local/bin".into()));
        });
        page.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, _| {
            // Only the card of Codex has it; its words are those of `older_note`.
            assert_eq!(window.find_all("older-copy").len(), 1);
        });
        let _ = std::fs::remove_dir_all(data);
    }
}
