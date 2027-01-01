//! The menus of a new task: its agent with the account, the model and how hard that thinks, and the mode.

use super::model_menu::{self, Pick, PickMode, Shown};
use super::picker::{self, Chosen, Looks};
use super::popup::{Item, Opener, Opens, Row};
use super::{Shared, account_key, icons};
use agentmind_desktop::app::{Choice, HERE, Login, Mode, Model, Other, Reply, Whose, known, mode_for, unchecked};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::task::{Picked, STARTS};
use agentmind_desktop::words;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct AgentMenu {
    shared: Shared,
    agent: Agent,
    computer: String,
    /// By computer, agent and account.
    lists: HashMap<Key, Reply<Vec<Model>>>,
    reading: Task<()>,
    opener: Entity<Opener>,
    modes: Entity<Opener>,
    /// The original choice for this task, on this computer: translating it through a third agent can lose its meaning.
    chosen: Option<(String, Agent, Mode)>,
    /// The box of the task, which gets the keyboard when a menu closes.
    back: FocusHandle,
    /// Devices and agents, as in `account_key`, whose account the person chose for this task.
    took: HashSet<String>,
}

type Key = (String, &'static str, Option<String>);

impl EventEmitter<Chosen> for AgentMenu {}

impl AgentMenu {
    pub fn new(shared: Shared, back: FocusHandle, cx: &mut Context<Self>) -> Self {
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
            chosen: None,
            back,
            took: HashSet::new(),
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

    /// Why the chosen one cannot start on the chosen computer, which can have changed since.
    pub fn cannot(&self) -> Option<String> {
        self.shared.backend.cannot_start(&self.computer, self.agent)
    }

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

    pub fn read(&mut self, cx: &mut Context<Self>) {
        if self.shared.held.get() {
            return;
        }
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

    /// None where it has one.
    fn logins(&self, agent: Agent) -> Vec<Other> {
        let all = self.shared.backend.logins_on(&self.computer, agent);
        if all.len() > 1 { all } else { Vec::new() }
    }

    fn whose(&self) -> Option<Login> {
        self.shared.whose(&self.computer, self.agent, self.account().as_deref())
    }

    fn look(&self, cx: &mut Context<Self>) {
        if self.computer == HERE && !self.shared.held.get() {
            self.shared.ask_whose(self.agent, self.account(), cx);
        }
    }

    /// The others only once: asking often can end a login. Those of another device are asked there.
    fn look_at_all(&self, cx: &mut Context<Self>) {
        if self.computer != HERE {
            return;
        }
        for agent in self.agents() {
            for Other { login, .. } in
                self.logins(agent).into_iter().filter(|other| other.login.whose == Whose::NotAsked)
            {
                self.shared.ask_whose(agent, login.id, cx);
            }
        }
    }

    /// None is the usual one.
    pub fn account(&self) -> Option<String> {
        self.login()?.id
    }

    pub fn login(&self) -> Option<Login> {
        self.takes(self.agent).0
    }

    /// The one chosen last, or one with more left when that has less than a tenth and the person did not choose it for this
    /// task, with why. Never by itself for a running session (`docs/adr/0029`): nothing starts before Enter.
    fn takes(&self, agent: Agent) -> (Option<Login>, Option<String>) {
        let last = self.shared.last_account(&self.computer, agent);
        if self.took.contains(&account_key(&self.computer, agent)) || self.logins(agent).is_empty() {
            return (last, None);
        }
        let id = last.as_ref().and_then(|login| login.id.as_deref());
        match self.shared.backend.instead_on(&self.computer, agent, id) {
            Some((why, login)) => (Some(login).filter(|login| login.id.is_some()), Some(why)),
            None => (last, None),
        }
    }

    /// For the quiet line below the box.
    pub fn instead(&self) -> Option<String> {
        self.takes(self.agent).1
    }

    fn pick_account(&mut self, account: Option<String>, cx: &mut Context<Self>) {
        {
            let (mut last, agent) = (self.shared.last.borrow_mut(), account_key(&self.computer, self.agent));
            match account {
                Some(id) => last.accounts.insert(agent.clone(), id),
                None => last.accounts.remove(&agent),
            };
            self.took.insert(agent);
        }
        self.read(cx);
        cx.emit(Chosen);
    }

    fn take_login(&mut self, agent: Agent, account: Option<String>, cx: &mut Context<Self>) {
        if agent != self.agent {
            self.change(agent, cx);
        }
        self.pick_account(account, cx);
    }

    fn list(&self) -> Option<&Reply<Vec<Model>>> {
        self.lists.get(&self.key())
    }

    fn picked(&self) -> Picked {
        self.shared.last.borrow().picked.get(self.agent.name()).cloned().unwrap_or_default().among(self.list())
    }

    pub fn choice(&self) -> Choice {
        Choice { mode: self.mode().map(|mode| mode.id), ..self.picked().choice() }
    }

    fn modes(&self) -> Vec<Mode> {
        self.shared.backend.modes(&self.computer, self.agent)
    }

    /// None leaves it to the agent.
    fn mode(&self) -> Option<Mode> {
        let mode = match self.carried() {
            Some((from, mode)) if from == self.agent => mode.clone(),
            Some((from, mode)) => mode_for(Some(from), Some(mode), self.agent)?,
            None => {
                let last = self.shared.last.borrow().modes.get(self.agent.name()).filter(|id| !unchecked(id))?.clone();
                known(self.agent, &last).unwrap_or(Mode { id: last, ..Mode::default() })
            }
        };
        let offered = self.modes().into_iter().find(|offered| offered.id == mode.id);
        // Its own start mode would do more than read. Without one of this name it refuses the task.
        offered.or(Some(mode).filter(|mode| self.agent == Agent::OpenCode && mode.id == "plan"))
    }

    /// One without checks is for the computer where the person said yes to it.
    fn carried(&self) -> Option<(Agent, &Mode)> {
        let here = |(computer, _, mode): &&(String, Agent, Mode)| *computer == self.computer || !mode.is_unchecked();
        self.chosen.as_ref().filter(here).map(|(_, from, mode)| (*from, mode))
    }

    /// That the agent gets a mode with fewer rights than the chosen one.
    pub fn fewer(&self) -> Option<String> {
        let (from, had) = self.carried()?;
        if self.agent == Agent::Grok && self.modes().is_empty() {
            // Until it has answered, it can be version 2.
            return self.list().map(|_| "Grok Build 1 has no modes, so it decides itself".into());
        }
        words::fewer((Some(from), had), self.agent, self.mode().as_ref())
    }

    /// The next task begins with the usual checks.
    pub fn started(&mut self, cx: &mut Context<Self>) {
        self.chosen = None;
        self.took.clear();
        cx.notify();
    }

    fn pick_mode(&mut self, mode: Option<Mode>, cx: &mut Context<Self>) {
        self.chosen = mode.clone().map(|mode| (self.computer.clone(), self.agent, mode));
        if !mode.as_ref().is_some_and(Mode::is_unchecked) {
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

    fn change(&mut self, agent: Agent, cx: &mut Context<Self>) {
        if self.chosen.is_none() {
            self.chosen = self.mode().map(|mode| (self.computer.clone(), self.agent, mode));
        }
        self.agent = agent;
        self.shared.last.borrow_mut().agent = agent.name().into();
        self.read(cx);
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
        let words = model_menu::label(model.unwrap_or(agent.into()), effort, cx);
        let looks = Looks { bright: true, small: true, open: menu.opener.read(cx).is_open(), disabled };
        let button = picker::button("Agent", icons::agent(Some(menu.agent)), words, looks, cx)
            .accessibility_label(label.into_iter().flatten().collect::<Vec<_>>().join(", "));
        let view = this.clone();
        Opens::new("agent", "Agent", this, rows, button)
            .opener(&menu.opener)
            .back(Some(menu.back.clone()))
            .anchor(Anchor::BottomLeft)
            .aside()
            .on_open_change(move |open, _, cx| {
                if open {
                    view.update(cx, |this, cx| {
                        // The account can have changed with what is known of its limits.
                        if this.list().is_none() {
                            this.read(cx);
                        }
                        this.look(cx);
                        this.look_at_all(cx);
                    });
                }
            })
    }

    pub fn draw_mode(this: &Entity<Self>, narrow: bool, disabled: bool, cx: &App) -> Option<impl IntoElement + use<>> {
        let menu = this.read(cx);
        if menu.modes().is_empty() {
            return None;
        }
        let mode = menu.mode();
        let name = mode.as_ref().map_or("Default mode", |mode| &mode.name).to_string();
        let shown = Shown {
            id: mode.as_ref().map(|mode| mode.id.as_str()),
            name,
            note: menu.fewer(),
            narrow,
            disabled,
            back: Some(menu.back.clone()),
        };
        Some(model_menu::mode_button(&menu.modes, this, mode_rows, shown, cx))
    }
}

fn mode_rows(this: &Entity<AgentMenu>, cx: &mut App) -> Vec<Row> {
    let (menu, view) = (this.read(cx), this.clone());
    let pick: PickMode = Rc::new(move |mode, cx| view.update(cx, |this, cx| this.pick_mode(mode, cx)));
    let free = format!("{} decides", words::speaker(Some(menu.agent)));
    let risk = words::without_checks(Some(menu.agent), menu.computer == HERE);
    let note = menu.fewer().unwrap_or_else(|| words::checks(Some(menu.agent)));
    model_menu::modes(&menu.modes(), menu.mode().as_ref().map(|mode| mode.id.as_str()), Some(free), &risk, &note, pick)
}

fn rows(this: &Entity<AgentMenu>, cx: &mut App) -> Vec<Row> {
    let menu = this.read(cx);
    let agent = menu.agent;
    let picked = menu.picked();
    let list = menu.list().cloned();
    let cannot = menu.cannot().map(|why| SharedString::from(words::brief(&why)));
    let off = cannot.is_some();
    let about = cannot.or_else(|| menu.whose().map(|login| words::whose(&login).into()));
    let agents = menu.agents().into_iter().map(|each| {
        let logins = menu.logins(each);
        let takes = menu.takes(each).0.and_then(|login| login.id);
        let note = logins.iter().find(|other| other.login.id == takes).map(|other| other.login.name.clone().into());
        let beside = logins.into_iter().map(|Other { login, full }| {
            let (this, id) = (this.clone(), login.id.clone());
            let take =
                move |_: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.take_login(each, id.clone(), cx));
            Row::Item(Item {
                name: login.full().into(),
                now: each == agent && login.id == takes,
                about: full.map(|until| words::full_until(&until).into()),
                stays: true,
                take: Some(Rc::new(take)),
                ..Item::default()
            })
        });
        let this = this.clone();
        let take = move |_: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.change(each, cx));
        Row::Item(Item {
            note,
            beside: beside.collect(),
            name: words::agent(Some(each)).unwrap_or_default().into(),
            icon: Some(Box::new(icons::agent(Some(each)))),
            // Below all of them it would push the models out of view.
            about: about.clone().filter(|_| each == agent),
            now: each == agent,
            off: off && each == agent,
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
        Some(Ok(all)) if all.is_empty() => Vec::new(),
        Some(Ok(all)) => {
            let any = model_menu::usual("Default", &picked, pick.clone());
            std::iter::once(any).chain(model_menu::models(&all, &picked, pick)).collect()
        }
    };
    let rule = (!below.is_empty()).then_some(Row::Rule);
    agents.chain(rule).chain(below).collect()
}

#[cfg(test)]
mod tests {
    use super::{AgentMenu, HERE};
    use crate::ui::Shared;
    use agentmind_desktop::graph::Agent;
    use gpui_kit::{AppContext, TestAppContext};

    #[gpui_kit::test]
    fn the_mode_stays_for_this_task_across_accounts_and_agents(cx: &mut TestAppContext) {
        use agentmind::accounts::{Who, add, note_who};
        use agentmind_desktop::app::known;
        let data = std::env::temp_dir().join(format!("agentmind-task-mode-{}", std::process::id()));
        let work = add(&data, Agent::Claude).unwrap().id;
        let who = Who { name: "Work".into(), ..Who::default() };
        note_who(&data, Agent::Claude, Some(&work), Some(&who)).unwrap();
        let shared = Shared::made_up(data.clone(), cx);
        shared.held.set(true);
        let menu = cx.new(|cx| AgentMenu::new(shared, cx.focus_handle(), cx));
        menu.update(cx, |menu, cx| {
            let free = known(Agent::Claude, "bypassPermissions");
            menu.pick_mode(free.clone(), cx);
            menu.pick_account(Some(work.clone()), cx);
            assert_eq!(menu.account(), Some(work));
            assert_eq!(menu.mode(), free);
            menu.change(Agent::Codex, cx);
            assert_eq!(menu.mode(), known(Agent::Codex, "full-access"));
            menu.started(cx);
            assert_eq!(menu.mode(), None);
            menu.pick_mode(known(Agent::Codex, "approve-for-me"), cx);
            menu.change(Agent::Copilot, cx);
            assert_eq!(menu.mode(), known(Agent::Copilot, "interactive"));
            assert_eq!(menu.fewer().unwrap(), "Copilot has no mode like Approve for me, so it gets Interactive");
            menu.change(Agent::OpenCode, cx);
            assert_eq!(menu.choice().mode.as_deref(), Some("plan"), "also before OpenCode has named its modes");
            menu.change(Agent::Codex, cx);
            assert_eq!((menu.mode(), menu.fewer()), (known(Agent::Codex, "approve-for-me"), None));
            // Another device keeps a mode with checks, and never one without.
            menu.change(Agent::Claude, cx);
            menu.chosen = Some((HERE.into(), Agent::Codex, known(Agent::Codex, "read-only").unwrap()));
            menu.computer = "studio".into();
            assert_eq!(menu.carried().map(|(_, mode)| mode.id.as_str()), Some("read-only"));
            menu.chosen = Some((HERE.into(), Agent::Claude, free.unwrap()));
            assert_eq!(menu.carried(), None);
        });
        let _ = std::fs::remove_dir_all(data);
    }

    #[gpui_kit::test]
    fn the_accounts_of_an_agent_stand_beside_it(cx: &mut TestAppContext) {
        use agentmind::accounts::{Who, add, note_who};
        let data = std::env::temp_dir().join(format!("agentmind-task-accounts-{}", std::process::id()));
        let work = add(&data, Agent::Codex).unwrap().id;
        note_who(&data, Agent::Codex, Some(&work), Some(&Who { name: "Work".into(), ..Who::default() })).unwrap();
        let shared = Shared::made_up(data.clone(), cx);
        shared.held.set(true);
        let menu = cx.new(|cx| AgentMenu::new(shared, cx.focus_handle(), cx));
        let codex = |cx: &mut TestAppContext| {
            let rows = cx.update(|cx| super::rows(&menu, cx));
            let row = rows.iter().filter_map(|row| row.item()).find(|item| item.name == "Codex").unwrap();
            let beside = row.beside.iter().filter_map(|row| row.item());
            (row.now, beside.map(|login| (login.name.to_string(), login.now)).collect::<Vec<_>>())
        };
        let (now, beside) = codex(cx);
        assert!(!now && beside.len() == 2 && beside.iter().all(|(_, now)| !now), "{beside:?}");
        menu.update(cx, |menu, cx| menu.take_login(Agent::Codex, Some(work.clone()), cx));
        let (now, beside) = codex(cx);
        assert!(now && beside.contains(&("Work".into(), true)), "{beside:?}");
        let rows = cx.update(|cx| super::rows(&menu, cx));
        let one = rows.iter().filter_map(|row| row.item()).find(|item| item.name == "Claude Code").unwrap();
        assert!(one.beside.is_empty() && one.note.is_none(), "one account has no arrow");
        let _ = std::fs::remove_dir_all(data);
    }
}
