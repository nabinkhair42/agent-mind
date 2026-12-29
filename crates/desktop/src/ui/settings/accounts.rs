use super::super::Shared;
use super::super::parts;
use super::super::popup::{Item, Opens, Row};
use super::super::terminal::{Ended, Terminals};
use super::{Note, finish, line, say};
use crate::theme;
use agentmind_desktop::app::{App as Backend, Login, Reply, shown_path};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::settings::{add_on_here, same_login};
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;
use std::collections::BTreeMap;
use std::sync::Arc;

const ABOUT: &str = "For work and your own. A new one starts without settings, skills and MCP servers.";

/// Behind it for Copilot, whose sessions in the editor have the login of that.
const IN_VSCODE: &str = "VS Code keeps a login of its own, which you change there.";

const OUT: &str = "Not signed in";
const RENAME: &str = "Leave it empty for the name of the login. It stays on this device.";

/// None is the usual account, as in `Login`.
type Id = Option<String>;

pub struct Accounts {
    shared: Shared,
    agent: Agent,
    /// What the agent's program said about each. One that is missing was not asked, or has not answered.
    signed: BTreeMap<Id, Reply<bool>>,
    signing: Option<(Id, Entity<Terminals>, Subscription)>,
    adding: bool,
    failed: Option<String>,
}

impl Accounts {
    pub fn new(shared: Shared, agent: Agent) -> Self {
        Self { shared, agent, signed: BTreeMap::new(), signing: None, adding: false, failed: None }
    }

    /// Asks whose each is, once it is known that the program is here: the page itself does not wait for that. The
    /// person can have signed in elsewhere since a no.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        for login in self.logins() {
            if self.signed.get(&login.id) != Some(&Ok(true)) {
                self.ask(login.id, false, cx);
            }
        }
    }

    /// Cline says nowhere who is signed in.
    fn logins(&self) -> Vec<Login> {
        if self.agent == Agent::Cline {
            return Vec::new();
        }
        self.shared.backend.accounts(self.agent)
    }

    /// Asks once whether somebody is signed in. `again` is for when that has probably changed.
    fn ask(&mut self, id: Id, again: bool, cx: &mut Context<Self>) {
        let (backend, agent, asked) = (self.shared.backend.clone(), self.agent, id.clone());
        let answer = cx.background_spawn(async move { backend.signed_in(agent, asked.as_deref(), again) });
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
            self.ask(id, true, cx);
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
                this.ask(id, true, cx);
            }
            cx.notify();
        });
        self.signing = Some((id, terminals, ended));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some((_, terminals, _)) = self.signing.take() {
            terminals.update(cx, |terminals, cx| terminals.end(cx));
        }
        cx.notify();
    }

    fn name(&mut self, login: Login, window: &mut Window, cx: &mut Context<Self>) {
        let now = if login.given { login.name.clone() } else { String::new() };
        let own = [&login.who.name, &login.who.email].into_iter().find(|name| !name.is_empty());
        let own = own.map_or("Work".into(), |name| SharedString::from(name.clone()));
        let this = cx.weak_entity();
        parts::ask_for_name("Rename account", RENAME, (now, own), window, cx, move |name, window, cx| {
            let id = login.id.clone();
            let _ = this.update(cx, |this, cx| {
                let agent = this.agent;
                this.change(window, cx, move |backend| backend.rename_account(agent, id.as_deref(), &name))
            });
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
            finish(&this, added.clone().err(), cx, |this, window, cx| {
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
            self.ask(None, false, cx);
        }
    }

    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&Backend) -> Reply<()> + Send + 'static,
    ) {
        self.failed = None;
        cx.notify();
        let backend = self.shared.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let failed = cx.background_spawn(async move { change(&backend) }).await.err();
            finish(&this, failed.clone(), cx, |this, _, cx| {
                this.failed = failed;
                cx.notify();
            });
        })
        .detach();
    }

    fn remove(&mut self, id: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, agent, asked) = (self.shared.backend.clone(), self.agent, id.clone());
        let folder = cx.background_spawn(async move { backend.account_folder(agent, &asked) });
        cx.spawn_in(window, async move |this, cx| {
            let folder = folder.await.map(|folder| shown_path(&folder.to_string_lossy())).unwrap_or_default();
            let about =
                format!("AgentMind only forgets it. Its login and its sessions stay on this device, in {folder}");
            let ask = move |alert, _: &mut Window, cx: &mut App| {
                let (this, id) = (this.clone(), id.clone());
                parts::asking_to_lose(alert, format!("Remove {name}?"), about.clone(), "Remove", cx).on_ok(
                    move |_, window, cx| {
                        let id = id.clone();
                        let _ = this.update(cx, |this, cx| {
                            if this.signing.as_ref().is_some_and(|(signing, ..)| signing.as_ref() == Some(&id)) {
                                this.close(cx);
                            }
                            this.signed.remove(&Some(id.clone()));
                            this.change(window, cx, move |backend| backend.remove_account(&id));
                        });
                        true
                    },
                )
            };
            let _ = cx.update(|window, cx| window.open_alert_dialog(cx, ask));
        })
        .detach();
    }

    fn account(&self, ix: usize, login: Login, same: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let signing = self.signing.as_ref().is_some_and(|(id, ..)| *id == login.id);
        let from_outside = Backend::login_from_outside(self.agent).filter(|_| login.id.is_none());
        let note: Note = match self.signed.get(&login.id) {
            // It beats what the folder has, and nobody would see whose account pays.
            _ if let Some(variable) = from_outside => Err(format!("Uses the login in {variable}").into()),
            // The address stands there from the last time.
            None => Ok(login.email().unwrap_or("Looking").to_string().into()),
            Some(Ok(true)) if let Some(same) = same => Ok(format!("{} · Same email as {same}", login.who.email).into()),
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
        let several = self.logins().len() > 1;
        let title =
            if several || login.known() { login.title().to_string().into() } else { SharedString::from("Account") };
        // With one there is no other to tell it from.
        let menu = several.then(|| {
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
        });
        let control = h_flex().gap(theme::CLOSE).children(button).children(menu);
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
        let rows = self.logins();
        let add = if let Some(why) = words::one_account(self.agent) {
            line("Accounts", say("about-accounts", Ok(why.into()), cx), div())
        } else {
            let add = parts::small(parts::normal("add-account", "Add account"));
            let add = parts::starts(add, IconName::Plus, self.adding)
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
            let about = if self.agent == Agent::Copilot { format!("{ABOUT} {IN_VSCODE}") } else { ABOUT.into() };
            let about = self.failed.clone().map_or(Ok(about.into()), |why| Err(why.into()));
            line("Accounts", say("about-accounts", about, cx), add)
        };
        let same: Vec<_> = (0..rows.len()).map(|ix| same_login(&rows, ix).map(str::to_string)).collect();
        let rows = rows.into_iter().zip(same).enumerate();
        let rows: Vec<_> = rows.map(|(ix, (login, same))| self.account(ix, login, same, cx)).collect();
        v_flex().child(add).children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui_kit::component::Root;

    #[gpui_kit::test]
    fn a_change_that_failed_is_told_also_when_its_page_was_left(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-left-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let empty = cx.new(|_| Accounts::new(shared.clone(), Agent::Codex));
            Root::new(empty, window, cx)
        });
        let mut told = |leaves: bool| {
            let page = cx.update(|_, cx| cx.new(|_| Accounts::new(shared.clone(), Agent::Codex)));
            cx.update(|window, cx| {
                page.update(cx, |page, cx| page.change(window, cx, |_| Err("The disk is full.".into())))
            });
            let stays = (!leaves).then_some(page);
            cx.run_until_parked();
            let failed = stays.is_some_and(|page| page.read_with(cx, |page, _| page.failed.is_some()));
            (failed, cx.update(|window, cx| window.notifications(cx).len()))
        };
        assert_eq!([told(false), told(true)], [(true, 0), (false, 1)]);
        let _ = std::fs::remove_dir_all(data);
    }
}
