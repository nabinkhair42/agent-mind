//! Which agent does a new task, with which model and how hard that thinks: one quiet button and its menu. A second one is
//! for the mode that it works in.

use super::model_menu::{self, Pick, PickMode, Shown};
use super::picker::{self, Chosen, Looks};
use super::popup::{Item, Opener, Opens, Row};
use super::{Shared, icons};
use agentmind_desktop::app::{Choice, HERE, Login, Mode, Model, Reply, unchecked};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::task::{Picked, STARTS};
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use std::collections::HashMap;
use std::rc::Rc;

pub struct AgentMenu {
    shared: Shared,
    agent: Agent,
    /// Models are listed by the agent's program on the computer that the task is for.
    computer: String,
    /// By computer, agent and account.
    lists: HashMap<Key, Reply<Vec<Model>>>,
    reading: Task<()>,
    opener: Entity<Opener>,
    modes: Entity<Opener>,
    /// The mode without checks, only for the next task with this agent on this computer.
    free: Option<(Key, String)>,
    accounts: Entity<Opener>,
}

type Key = (String, &'static str, Option<String>);

impl EventEmitter<Chosen> for AgentMenu {}

impl AgentMenu {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        let agent =
            Agent::named(&shared.last.borrow().agent).filter(|agent| STARTS.contains(agent)).unwrap_or(STARTS[0]);
        let mut this = Self {
            shared,
            agent,
            computer: HERE.into(),
            lists: HashMap::new(),
            reading: Task::ready(()),
            opener: cx.new(Opener::new),
            modes: cx.new(Opener::new),
            free: None,
            accounts: cx.new(Opener::new),
        };
        this.read(cx);
        this
    }

    pub fn agent(&self) -> Agent {
        self.agent
    }

    pub fn is_open(&self, cx: &App) -> bool {
        self.opener.read(cx).is_open()
    }

    /// Those that can start there, and the one that is chosen.
    fn agents(&self) -> Vec<Agent> {
        STARTS
            .into_iter()
            .filter(|agent| *agent == self.agent || self.shared.backend.can_start(&self.computer, *agent))
            .collect()
    }

    /// Reads the models again, also when it is the same computer: a program can have been updated.
    pub fn aim(&mut self, computer: String, cx: &mut Context<Self>) {
        self.computer = computer;
        self.read(cx);
    }

    /// Asks a program or another computer. What it said the last time stands there until then.
    fn read(&mut self, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        let key = self.key();
        let (agent, account) = (self.agent, self.account());
        self.reading = cx.spawn(async move |this, cx| {
            let computer = key.0.clone();
            let list = cx.background_spawn(async move { backend.models(&computer, agent, account.as_deref()) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.lists.get(&key) != Some(&list) {
                    this.lists.insert(key, list);
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    fn key(&self) -> Key {
        (self.computer.clone(), self.agent.name(), self.account())
    }

    /// Those of the agent, when there is something to choose. Another computer never hears of them.
    fn logins(&self) -> Vec<Login> {
        let mut all = if self.computer == HERE { self.shared.backend.accounts(self.agent) } else { Vec::new() };
        all.retain(|login| !login.empty);
        if all.len() > 1 { all } else { Vec::new() }
    }

    /// Whose login the agent has. Only what is known here: its program is asked while the menu is open.
    fn whose(&self) -> Option<Login> {
        let all = if self.computer == HERE { self.shared.backend.accounts(self.agent) } else { Vec::new() };
        let account = self.account();
        all.into_iter().find(|login| login.id == account)
    }

    /// Asks the agent's program whose login it has. An answer is good for some minutes.
    fn look(&self, cx: &mut Context<Self>) {
        let (backend, agent) = (self.shared.backend.clone(), self.agent);
        let Some(login) = self.whose() else { return };
        let ask = cx.background_spawn(async move { backend.signed_in(agent, login.id.as_deref(), false) });
        cx.spawn(async move |this, cx| {
            let _ = ask.await; // The menu works without it.
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// The account that the task starts with, the one that was chosen last. None is the usual one.
    pub fn account(&self) -> Option<String> {
        self.login()?.id
    }

    pub fn login(&self) -> Option<Login> {
        let last = self.shared.last.borrow().accounts.get(self.agent.name()).cloned()?;
        self.logins().into_iter().find(|login| login.id.as_ref() == Some(&last))
    }

    fn pick_account(&mut self, account: Option<String>, cx: &mut Context<Self>) {
        {
            let (mut last, agent) = (self.shared.last.borrow_mut(), self.agent.name().to_string());
            match account {
                Some(id) => last.accounts.insert(agent, id),
                None => last.accounts.remove(&agent),
            };
        }
        self.read(cx);
        cx.emit(Chosen);
    }

    fn list(&self) -> Option<&Reply<Vec<Model>>> {
        self.lists.get(&self.key())
    }

    fn picked(&self) -> Picked {
        self.shared.last.borrow().picked.get(self.agent.name()).cloned().unwrap_or_default().among(self.list())
    }

    /// What the task starts with.
    pub fn choice(&self) -> Choice {
        Choice { mode: self.mode().map(|mode| mode.id), ..self.picked().choice() }
    }

    /// Those that a task can begin in there.
    fn modes(&self) -> Vec<Mode> {
        self.shared.backend.modes(&self.computer, self.agent)
    }

    /// The one that was chosen last. None leaves it to the agent.
    fn mode(&self) -> Option<Mode> {
        let free = self.free.as_ref().filter(|(key, _)| *key == self.key()).map(|(_, id)| id.clone());
        let last = free
            .or_else(|| self.shared.last.borrow().modes.get(self.agent.name()).cloned().filter(|id| !unchecked(id)))?;
        self.modes().into_iter().find(|mode| mode.id == last)
    }

    /// The task started, and the next one begins with the usual checks.
    pub fn started(&mut self, cx: &mut Context<Self>) {
        self.free = None;
        cx.notify();
    }

    fn pick_mode(&mut self, mode: Option<Mode>, cx: &mut Context<Self>) {
        self.free = mode.as_ref().filter(|mode| mode.is_unchecked()).map(|mode| (self.key(), mode.id.clone()));
        if self.free.is_none() {
            let (mut last, agent) = (self.shared.last.borrow_mut(), self.agent.name().to_string());
            match mode {
                Some(mode) => last.modes.insert(agent, mode.id),
                None => last.modes.remove(&agent),
            };
        }
        cx.emit(Chosen);
        cx.notify();
    }

    fn pick(&mut self, picked: Picked, cx: &mut Context<Self>) {
        self.shared.last.borrow_mut().picked.insert(self.agent.name().into(), picked);
        cx.emit(Chosen);
        cx.notify();
    }

    /// Another agent, without the click that `Chosen` stands for.
    pub fn turn_to(&mut self, agent: Agent, cx: &mut Context<Self>) {
        self.agent = agent;
        self.shared.last.borrow_mut().agent = agent.name().into();
        self.read(cx);
    }

    fn change(&mut self, agent: Agent, cx: &mut Context<Self>) {
        self.turn_to(agent, cx);
        self.look(cx);
        cx.emit(Chosen);
    }

    pub fn draw(this: &Entity<Self>, disabled: bool, cx: &App) -> impl IntoElement + use<> {
        let menu = this.read(cx);
        let (agent, picked) = (words::agent(Some(menu.agent)).unwrap_or_default(), menu.picked());
        let model = picked.model.as_ref().map(|model| words::model(&model.name).to_string());
        let effort = picked.effort.as_deref().map(words::effort);
        let label = [
            Some(format!("Agent: {agent}")),
            model.as_ref().map(|name| format!("model: {name}")),
            effort.as_ref().map(|effort| format!("effort: {effort}")),
        ];
        // Without a model the agent decides.
        let words = model_menu::label(model.unwrap_or(agent.into()), effort, cx);
        let looks = Looks { bright: true, small: true, open: menu.opener.read(cx).is_open(), disabled };
        let button = picker::button("Agent", icons::agent(Some(menu.agent)), words, looks, cx)
            .accessibility_label(label.into_iter().flatten().collect::<Vec<_>>().join(", "));
        let view = this.clone();
        Opens::new("agent", "Agent", this, rows, button)
            .opener(&menu.opener)
            .anchor(Anchor::BottomLeft)
            .aside()
            .on_open_change(move |open, _, cx| {
                if open {
                    view.update(cx, |this, cx| this.look(cx));
                }
            })
    }

    /// Nothing where the agent has only one account.
    pub fn draw_account(this: &Entity<Self>, disabled: bool, cx: &App) -> Option<impl IntoElement + use<>> {
        let menu = this.read(cx);
        let (account, logins) = (menu.account(), menu.logins());
        let name = logins.into_iter().find(|login| login.id == account)?.name;
        let looks = Looks { bright: true, small: true, open: menu.accounts.read(cx).is_open(), disabled };
        let words = model_menu::label(name.clone(), None, cx);
        let button = picker::button("Account", IconName::User.into(), words, looks, cx)
            .accessibility_label(format!("Account: {name}"));
        Some(
            Opens::new("account", "Account", this, account_rows, button)
                .opener(&menu.accounts)
                .anchor(Anchor::BottomLeft),
        )
    }

    /// Nothing where no mode can be chosen. In a narrow box only its icon.
    pub fn draw_mode(this: &Entity<Self>, narrow: bool, disabled: bool, cx: &App) -> Option<impl IntoElement + use<>> {
        let menu = this.read(cx);
        if menu.modes().is_empty() {
            return None;
        }
        let mode = menu.mode();
        let name = mode.as_ref().map_or("Default mode", |mode| &mode.name).to_string();
        let shown = Shown { id: mode.as_ref().map(|mode| mode.id.as_str()), name, narrow, disabled };
        Some(model_menu::mode_button(&menu.modes, this, mode_rows, shown, cx))
    }
}

fn account_rows(this: &Entity<AgentMenu>, cx: &mut App) -> Vec<Row> {
    let menu = this.read(cx);
    let now = menu.account();
    let row = |login: Login| {
        let (this, id) = (this.clone(), login.id.clone());
        let take = move |_: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.pick_account(id.clone(), cx));
        Row::Item(Item {
            name: login.title().to_string().into(),
            about: login.email().map(|email| email.to_string().into()),
            now: login.id == now,
            take: Some(Rc::new(take)),
            ..Item::default()
        })
    };
    menu.logins().into_iter().map(row).collect()
}

fn mode_rows(this: &Entity<AgentMenu>, cx: &mut App) -> Vec<Row> {
    let (menu, view) = (this.read(cx), this.clone());
    let pick: PickMode = Rc::new(move |mode, cx| view.update(cx, |this, cx| this.pick_mode(mode, cx)));
    let free = format!("{} decides", words::speaker(Some(menu.agent)));
    let risk = words::without_checks(Some(menu.agent), menu.computer == HERE);
    model_menu::modes(&menu.modes(), menu.mode().as_ref().map(|mode| mode.id.as_str()), Some(free), &risk, "", pick)
}

fn rows(this: &Entity<AgentMenu>, cx: &mut App) -> Vec<Row> {
    let menu = this.read(cx);
    let agent = menu.agent;
    let picked = menu.picked();
    let list = menu.list().cloned();
    let speaker = words::speaker(Some(agent));
    let whose = menu.whose().filter(Login::known).map(|login| SharedString::from(login.full()));
    let agents = menu.agents().into_iter().map(|each| {
        let this = this.clone();
        let take = move |_: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.change(each, cx));
        Row::Item(Item {
            name: words::agent(Some(each)).unwrap_or_default().into(),
            icon: Some(Box::new(icons::agent(Some(each)))),
            // Below all of them it would push the models out of view.
            about: whose.clone().filter(|_| each == agent),
            now: each == agent,
            take: Some(Rc::new(take)),
            stays: true,
            ..Item::default()
        })
    });
    let view = this.clone();
    let pick: Pick = Rc::new(move |picked, cx| view.update(cx, |this, cx| this.pick(picked, cx)));
    let below = match list {
        None => vec![Row::Soon("Looking for models".into())],
        Some(Err(why)) => vec![Row::Line(format!("The models cannot be listed. {why}").into())],
        Some(Ok(all)) if all.is_empty() => vec![Row::Line(format!("{speaker} decides which model it uses").into())],
        Some(Ok(all)) => {
            let any = {
                let pick = pick.clone();
                move |_: &mut Window, cx: &mut App| pick(Picked::default(), cx)
            };
            let any = Item {
                name: "Default".into(),
                note: Some(format!("{speaker} decides").into()),
                now: picked.model.is_none(),
                take: Some(Rc::new(any)),
                ..Item::default()
            };
            std::iter::once(Row::Item(any)).chain(model_menu::models(&all, &picked, pick)).collect()
        }
    };
    agents.chain([Row::Rule]).chain(below).collect()
}
