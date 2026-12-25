//! Which agent does a new task, with which model and how hard that thinks: one quiet button and its menu.

use super::picker::{self, Chosen};
use super::session_menu::roomy;
use super::{Shared, icons};
use crate::theme;
use agentmind_desktop::app::{Choice, HERE, Model, Reply};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::task::{self, Picked};
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::base::Side;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex};
use gpui_kit::*;
use std::collections::HashMap;

const AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];

pub struct AgentMenu {
    shared: Shared,
    agent: Agent,
    /// Models are listed by the agent's program on the computer that the task is for.
    computer: String,
    /// By computer and agent.
    lists: HashMap<(String, &'static str), Reply<Vec<Model>>>,
    reading: Task<()>,
    button: FocusHandle,
    open: Option<(Entity<PopupMenu>, Subscription)>,
}

impl EventEmitter<Chosen> for AgentMenu {}

impl AgentMenu {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        let agent = Agent::named(&shared.last.borrow().agent).filter(|agent| AGENTS.contains(agent)).unwrap_or(AGENTS[0]);
        let mut this = Self { shared, agent, computer: HERE.into(), lists: HashMap::new(), reading: Task::ready(()), button: cx.focus_handle(), open: None };
        this.read(cx);
        this
    }

    pub fn agent(&self) -> Agent {
        self.agent
    }

    /// Reads the models again, also when it is the same computer: a program can have been updated.
    pub fn aim(&mut self, computer: String, cx: &mut Context<Self>) {
        self.computer = computer;
        self.read(cx);
    }

    /// Asks a program or another computer. What it said the last time stands there until then.
    fn read(&mut self, cx: &mut Context<Self>) {
        let (backend, key, agent) = (self.shared.backend.clone(), self.key(), self.agent);
        self.reading = cx.spawn(async move |this, cx| {
            let computer = key.0.clone();
            let list = cx.background_spawn(async move { backend.models(&computer, agent) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.lists.get(&key) != Some(&list) {
                    this.lists.insert(key, list);
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    fn key(&self) -> (String, &'static str) {
        (self.computer.clone(), self.agent.name())
    }

    fn list(&self) -> Option<&Reply<Vec<Model>>> {
        self.lists.get(&self.key())
    }

    fn picked(&self) -> Picked {
        self.shared.last.borrow().picked.get(self.agent.name()).cloned().unwrap_or_default().among(self.list())
    }

    /// What the task starts with.
    pub fn choice(&self) -> Choice {
        let picked = self.picked();
        Choice { model: picked.model.map(|model| model.id), effort: picked.effort }
    }

    fn pick(&mut self, picked: Picked, cx: &mut Context<Self>) {
        // Only an effort that the new model has too.
        let picked = picked.among(self.list());
        self.shared.last.borrow_mut().picked.insert(self.agent.name().into(), picked);
        cx.emit(Chosen);
        cx.notify();
    }

    fn change(&mut self, agent: Agent, cx: &mut Context<Self>) {
        self.agent = agent;
        self.shared.last.borrow_mut().agent = agent.name().into();
        self.read(cx);
        cx.emit(Chosen);
    }

    /// Not inside an update of the entity, because the menu reads it.
    fn show(this: &Entity<Self>, open: bool, window: &mut Window, cx: &mut App) {
        let menu = open.then(|| {
            PopupMenu::build(window, cx, |menu, window, cx| {
                // The list can come while the menu is open.
                let mut shown = this.read(cx).list().cloned();
                cx.observe_in(this, window, move |menu, this, window, cx| {
                    let now = this.read(cx).list().cloned();
                    if now != shown {
                        shown = now;
                        menu.rebuild(window, cx, |menu, window, cx| fill(menu, &this, window, cx));
                    }
                })
                .detach();
                fill(menu.accessibility_label("Agent").check_side(Side::Right).min_w(theme::MENU), this, window, cx)
            })
        });
        if let Some(menu) = &menu {
            menu.focus_handle(cx).focus(window, cx);
        }
        this.update(cx, |this, cx| {
            this.open = menu.map(|menu| {
                let watch = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
                    this.open = None;
                    this.button.focus(window, cx);
                    cx.notify();
                });
                (menu, watch)
            });
            cx.notify();
        });
    }

    pub fn draw(this: &Entity<Self>, disabled: bool, cx: &App) -> impl IntoElement + use<> {
        let menu = this.read(cx);
        let (agent, picked) = (words::agent(Some(menu.agent)).unwrap_or_default(), menu.picked());
        // Without a list there is nothing to say about the model, and the menu tells why.
        let known = !matches!(menu.list(), Some(Err(_))) && !matches!(menu.list(), Some(Ok(models)) if models.is_empty());
        let model = known.then(|| picked.model.as_ref().map_or("Default".to_string(), |model| model.name.clone()));
        let effort = picked.effort.as_deref().map(words::effort);
        let label = [Some(format!("Agent: {agent}")), model.as_ref().map(|name| format!("model: {name}")), effort.as_ref().map(|effort| format!("effort: {effort}"))];
        let name = [Some(agent.to_string()), model].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let quiet = cx.theme().muted_foreground;
        let words = h_flex().min_w_0().child(div().min_w_0().truncate().child(name)).children(effort.map(|effort| div().flex_none().text_color(quiet).child(format!(" · {effort}"))));
        let button = picker::button("Agent", icons::agent(Some(menu.agent)), words, true, true, menu.open.is_some(), disabled, cx)
            .track_focus(&menu.button)
            .accessibility_label(label.into_iter().flatten().collect::<Vec<_>>().join(", "));
        let (popup, view) = (menu.open.as_ref().map(|(menu, _)| menu.clone()), this.clone());
        Popover::new("agent-menu")
            .anchor(Anchor::BottomLeft)
            .offset(theme::TIGHT)
            .appearance(false)
            // The menu closes itself, and knows that its second level belongs to it.
            .overlay_closable(false)
            .open(popup.is_some())
            .on_open_change(move |open, window, cx| Self::show(&view, *open, window, cx))
            .trigger(button)
            .content(move |_, _, _| div().ml(-picker::ASIDE).children(popup.clone()))
    }
}

/// A row with quiet words at its end.
fn row(name: impl Into<SharedString>, note: Option<String>, chosen: bool) -> PopupMenuItem {
    let name = name.into();
    let label = format!("{name}{}", note.as_ref().map(|note| format!(", {note}")).unwrap_or_default());
    let words = move |_: &mut Window, cx: &mut App| {
        let note = note.clone().map(|note| div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(note));
        h_flex().flex_1().h(theme::NAV_ROW).gap(theme::WIDE).justify_between().child(name.clone()).children(note)
    };
    PopupMenuItem::element(words).accessibility_label(label).checked(chosen)
}

/// Words that cannot be chosen.
fn line(words: String) -> PopupMenuItem {
    let label = words.clone();
    let words = move |_: &mut Window, cx: &mut App| div().w_full().max_w(theme::MENU).py(theme::ROW_SIDE).whitespace_normal().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(words.clone());
    PopupMenuItem::element(words).accessibility_label(label).disabled(true)
}

fn fill(menu: PopupMenu, this: &Entity<AgentMenu>, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let (agent, picked, list) = (this.read(cx).agent, this.read(cx).picked(), this.read(cx).list().cloned());
    let decides = format!("{} decides", words::speaker(Some(agent)));
    let menu = AGENTS.into_iter().fold(menu, |menu, each| {
        let this = this.clone();
        let item = row(words::agent(Some(each)).unwrap_or_default(), None, each == agent).icon(roomy(icons::agent(Some(each))));
        menu.item(item.on_click(move |_, _, cx| this.update(cx, |this, cx| this.change(each, cx))))
    });
    let menu = menu.separator();
    let models = match list {
        None => return menu.item(line("Looking for models".into())),
        Some(Err(why)) => return menu.item(line(format!("The models cannot be listed. {why}"))),
        Some(Ok(models)) if models.is_empty() => return menu.item(line(format!("{decides} which model it uses"))),
        Some(Ok(models)) => models,
    };
    let efforts = task::efforts(picked.model.as_ref(), &models);
    let usual = picked.model.as_ref().and_then(|model| model.effort.as_deref()).map_or(decides.clone(), words::effort);
    let icon = |icon| roomy(Icon::new(icon));
    let name = |what: &str, chosen: Option<String>| format!("{what}: {}", chosen.unwrap_or("Default".into()));

    let (view, now, title) = (this.clone(), picked.clone(), name("Model", picked.model.as_ref().map(|model| model.name.clone())));
    let menu = menu.submenu_with_icon(Some(icon(IconName::Cpu)), title, window, cx, move |menu, _, _| {
        let all = std::iter::once(None).chain(models.iter().cloned().map(Some));
        all.fold(menu.check_side(Side::Right).min_w(theme::SMALL_MENU), |menu, model| {
            let chosen = model.as_ref().map(|m| &m.id) == now.model.as_ref().map(|m| &m.id);
            let item = match &model {
                Some(model) => row(model.name.clone(), None, chosen),
                None => row("Default", Some(decides.clone()), chosen),
            };
            let (view, picked) = (view.clone(), Picked { model, effort: now.effort.clone() });
            menu.item(item.on_click(move |_, _, cx| view.update(cx, |this, cx| this.pick(picked.clone(), cx))))
        })
    });
    if efforts.is_empty() {
        let why = if picked.model.is_some() { "Not for this model" } else { "Choose a model first" };
        return menu.item(row("Effort", Some(why.into()), false).icon(icon(IconName::Gauge)).disabled(true));
    }
    let (view, title) = (this.clone(), name("Effort", picked.effort.as_deref().map(words::effort)));
    menu.submenu_with_icon(Some(icon(IconName::Gauge)), title, window, cx, move |menu, _, _| {
        let all = std::iter::once(None).chain(efforts.iter().cloned().map(Some));
        all.fold(menu.check_side(Side::Right).min_w(theme::SMALL_MENU), |menu, effort| {
            let item = match &effort {
                Some(name) => row(words::effort(name), None, effort == picked.effort),
                None => row("Default", Some(usual.clone()), picked.effort.is_none()),
            };
            let (view, picked) = (view.clone(), Picked { model: picked.model.clone(), effort });
            menu.item(item.on_click(move |_, _, cx| view.update(cx, |this, cx| this.pick(picked.clone(), cx))))
        })
    })
}
