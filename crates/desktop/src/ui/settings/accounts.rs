//! The accounts of Claude Code or of Codex on this computer: adding one, signing in to it, whose it is, its name, and forgetting it.

use super::super::Shared;
use super::super::parts;
use super::super::popup::{Item, Opens, Row};
use super::super::terminal::{Ended, Terminals};
use super::{Note, line, say};
use crate::theme;
use agentmind_desktop::app::{App as Backend, Login, Reply, shown_path};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::settings::add_on_here;
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

const ABOUT: &str = "For work and your own. A new one starts without settings, skills and MCP servers.";

const OUT: &str = "Not signed in";
const RENAME: &str = "Leave it empty for the name of the login. It stays on this device.";

/// None is the usual account, as in `Login`.
type Id = Option<String>;

pub struct Accounts {
    shared: Shared,
    agent: Agent,
    /// What the agent's program said about each. One that is missing was not asked, or has not answered.
    signed: BTreeMap<Id, Reply<bool>>,
    /// The terminal in which the person signs in, and to which account.
    signing: Option<(Id, Entity<Terminals>, Subscription)>,
    /// An account is being added.
    adding: bool,
    failed: Option<String>,
}

impl Accounts {
    pub fn new(shared: Shared, agent: Agent, cx: &mut Context<Self>) -> Self {
        let mut this = Self { shared, agent, signed: BTreeMap::new(), signing: None, adding: false, failed: None };
        // With one account nobody has to know, and asking starts a program.
        if this.logins().len() > 1 {
            this.logins().into_iter().for_each(|login| this.ask(login.id, cx));
        }
        this
    }

    fn logins(&self) -> Vec<Login> {
        self.shared.backend.accounts(self.agent)
    }

    /// Asks once whether somebody is signed in.
    fn ask(&mut self, id: Id, cx: &mut Context<Self>) {
        let (backend, agent, asked) = (self.shared.backend.clone(), self.agent, id.clone());
        let answer = cx.background_spawn(async move { backend.signed_in(agent, asked.as_deref()) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                // What was opened for it is done.
                if answer == Ok(true) && this.signing.as_ref().is_some_and(|(signing, ..)| *signing == id) {
                    this.close(cx);
                }
                this.signed.insert(id, answer);
                cx.notify();
            });
        })
        .detach();
    }

    /// The person came back to the window, perhaps from the page of the provider.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.signing.as_ref().map(|(id, ..)| id.clone()) {
            self.ask(id, cx);
        }
    }

    fn sign_in(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        let folder = std::env::home_dir().unwrap_or_default();
        let (backend, agent, of) = (self.shared.backend.clone(), self.agent, id.clone());
        let more = Arc::new(move || backend.terminal_for(agent, of.as_deref()));
        let terminals = cx.new(|cx| Terminals::new(folder, more, cx));
        if let Some(terminal) = terminals.read(cx).front() {
            terminal.update(cx, |terminal, cx| terminal.run(Backend::sign_in(agent).into(), cx));
        }
        terminals.focus_handle(cx).focus(window, cx);
        let ended = cx.subscribe(&terminals, |this, _, _: &Ended, cx| {
            if let Some((id, ..)) = this.signing.take() {
                this.ask(id, cx);
            }
            cx.notify();
        });
        self.signing = Some((id, terminals, ended));
        cx.notify();
    }

    /// Ends the terminal.
    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some((_, terminals, _)) = self.signing.take() {
            terminals.update(cx, |terminals, cx| terminals.end(cx));
        }
        cx.notify();
    }

    /// Asks for another name.
    fn name(&mut self, login: Login, window: &mut Window, cx: &mut Context<Self>) {
        let now = if login.given { login.name.clone() } else { String::new() };
        let own = [&login.who.name, &login.who.email].into_iter().find(|name| !name.is_empty());
        let own = own.map_or("Work".into(), |name| SharedString::from(name.clone()));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(own).default_value(now));
        let (this, first) = (cx.weak_entity(), Cell::new(true));
        window.open_alert_dialog(cx, move |alert, window, cx| {
            if first.replace(false) {
                name.update(cx, |name, cx| {
                    name.focus(window, cx);
                    name.select_all(window, cx);
                });
            }
            let (this, id, written) = (this.clone(), login.id.clone(), name.clone());
            parts::asking(alert, "Rename account", RENAME, "Rename", cx)
                .child(Input::new(&name).aria_label("Name"))
                .on_ok(move |_, _, cx| {
                    let (name, id) = (written.read(cx).value().to_string(), id.clone());
                    let _ = this.update(cx, |this, cx| {
                        let agent = this.agent;
                        this.change(cx, move |backend| backend.rename_account(agent, id.as_deref(), &name))
                    });
                    true
                })
        });
    }

    /// Adds one, and the person signs in to it. Who that is gives it its name.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.adding, self.failed) = (true, None);
        cx.notify();
        let (backend, agent, first) = (self.shared.backend.clone(), self.agent, self.logins().len() == 1);
        let added = cx.background_spawn(async move {
            let place = add_on_here();
            let place = place.as_ref().map(|(add_on, program)| (add_on.as_path(), program.as_path()));
            backend.add_account(agent, place)
        });
        cx.spawn_in(window, async move |this, cx| {
            let added = added.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.adding = false;
                match added {
                    Ok(id) => {
                        this.signed.insert(Some(id.clone()), Ok(false));
                        this.sign_in(Some(id), window, cx);
                    }
                    Err(why) => this.failed = Some(why),
                }
                cx.notify();
            });
        })
        .detach();
        // Now there is another one, so it matters.
        if first {
            self.ask(None, cx);
        }
    }

    /// Changes the list away from the window's thread.
    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&Backend) -> Reply<()> + Send + 'static) {
        self.failed = None;
        cx.notify();
        let backend = self.shared.backend.clone();
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move { change(&backend) }).await;
            let _ = this.update(cx, |this, cx| {
                this.failed = done.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn remove(&mut self, id: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.shared.backend.account_folder(self.agent, &id);
        let folder = folder.map(|folder| shown_path(&folder.to_string_lossy())).unwrap_or_default();
        let about = format!("AgentMind only forgets it. Its login and its sessions stay on this device, in {folder}");
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, id) = (this.clone(), id.clone());
            parts::asking_to_lose(alert, format!("Remove {name}?"), about.clone(), "Remove", cx).on_ok(
                move |_, _, cx| {
                    let id = id.clone();
                    let _ = this.update(cx, |this, cx| {
                        if this.signing.as_ref().is_some_and(|(signing, ..)| signing.as_ref() == Some(&id)) {
                            this.close(cx);
                        }
                        this.signed.remove(&Some(id.clone()));
                        this.change(cx, move |backend| backend.remove_account(&id));
                    });
                    true
                },
            )
        });
    }

    fn account(&self, ix: usize, login: Login, cx: &mut Context<Self>) -> AnyElement {
        let signing = self.signing.as_ref().is_some_and(|(id, ..)| *id == login.id);
        let from_outside = Backend::login_from_outside(self.agent).filter(|_| login.id.is_none());
        let note: Note = match self.signed.get(&login.id) {
            // It beats what the folder has, and nobody would see whose account pays.
            _ if let Some(variable) = from_outside => Err(format!("Uses the login in {variable}").into()),
            // The address stands there from the last time.
            None => Ok(login.email().unwrap_or("Looking").to_string().into()),
            Some(Ok(true)) => Ok(login.email().unwrap_or("Signed in").to_string().into()),
            Some(Ok(false)) => Ok(login.email().map_or(OUT.into(), |email| format!("{email} · {OUT}")).into()),
            Some(Err(why)) => Err(words::plainly(why).into()),
        };
        let out = self.signed.get(&login.id) == Some(&Ok(false)) && from_outside.is_none();
        let id = login.id.clone();
        let button = out.then(|| {
            let (name, icon) = if signing { ("Close", IconName::Close) } else { ("Sign in", IconName::LogIn) };
            parts::small(parts::normal(("sign-in", ix), name)).icon(icon).on_click(cx.listener(
                move |this, _, window, cx| {
                    if signing { this.close(cx) } else { this.sign_in(id.clone(), window, cx) }
                },
            ))
        });
        let title = SharedString::from(login.title().to_string());
        let menu = {
            let (id, name, about) = (login.id.clone(), login.full(), login.clone());
            let rows = move |this: &Entity<Self>, _: &mut App| {
                let (view, about) = (this.clone(), about.clone());
                let rename = move |window: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.name(about.clone(), window, cx))
                };
                let (view, name) = (this.clone(), name.clone());
                // The usual one belongs to the provider's program.
                let remove = id.clone().map(|id| {
                    let remove = move |window: &mut Window, cx: &mut App| {
                        view.update(cx, |this, cx| this.remove(id.clone(), name.clone(), window, cx))
                    };
                    Row::Item(Item { loses: true, ..Item::new("Remove", IconName::Trash, remove) })
                });
                std::iter::once(Row::Item(Item::new("Rename", IconName::Pencil, rename))).chain(remove).collect()
            };
            let button = parts::icon(("account-menu", ix), IconName::Ellipsis, format!("More for {title}"));
            Opens::new(("account-more", ix), "Account", &cx.entity(), rows, button).anchor(Anchor::TopRight)
        };
        let control = h_flex().gap(theme::CLOSE).children(button).child(menu);
        let terminal = self.signing.as_ref().filter(|_| signing).map(|(_, terminals, _)| {
            div()
                .h(theme::SIGN_IN)
                .mb(theme::NEAR)
                // The terminal paints its corners too, so it stays away from the round ones.
                .p(theme::TIGHT)
                .bg(cx.theme().background)
                .rounded(theme::RADIUS)
                .border_1()
                .border_color(cx.theme().border)
                .child(terminals.clone())
        });
        // One line for each, so that several still read as a list.
        let row = h_flex()
            .min_h(theme::NAV_ROW + theme::CLOSE * 2.)
            .gap(theme::NEAR)
            .child(div().flex_none().max_w(relative(0.5)).truncate().child(title))
            .child(say(("signed-in", ix), note, cx).flex_1().min_w_0().truncate())
            .child(control);
        v_flex().border_t_1().border_color(cx.theme().sidebar_accent).child(row).children(terminal).into_any_element()
    }
}

impl Render for Accounts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let logins = self.logins();
        let add = parts::starts(parts::small(parts::normal("add-account", "Add account")), IconName::Plus, self.adding)
            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
        let about = say("about-accounts", self.failed.clone().map_or(Ok(ABOUT.into()), |why| Err(why.into())), cx);
        let rows = if logins.len() > 1 { logins } else { Vec::new() };
        let rows: Vec<_> = rows.into_iter().enumerate().map(|(ix, login)| self.account(ix, login, cx)).collect();
        v_flex().child(line("Accounts", about, add)).children(rows)
    }
}
