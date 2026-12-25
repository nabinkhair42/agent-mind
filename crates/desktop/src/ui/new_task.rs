//! The New task page: what to do, on which computer, in which project and with which agent.

use super::composer::chooser::{Chooser, Target, add_button, with_list};
use super::composer::{field, known, problem, send_button, shelf, writing};
use super::agent_menu::AgentMenu;
use super::picker::{Choice, Chosen, Picker};
use super::{Shared, header, icons};
use crate::theme;
use agentmind_desktop::app::{Computer, HERE, RUNNING, Reply};
use agentmind_desktop::drafts::whole;
use agentmind_desktop::graph::{Agent, Folder};
use agentmind_desktop::{task, words};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::time::Duration;

/// The key of an unsent task among the drafts. No session has it.
const DRAFT: &str = "new-task";

/// How long to wait for the first words of a session that has started. Another computer sends them a little later.
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(PartialEq)]
enum Stage {
    Writing,
    /// The agent is asked to start, which can take half a minute.
    Starting,
    /// It runs as this session, which nothing has been read from yet.
    Started(String),
}

/// A task started, or did not. `NewTask::told` says why there is no session to open.
pub struct Ended;

/// Lives as long as the window, so leaving the page keeps what was typed and what is starting.
pub struct NewTask {
    shared: Shared,
    computers: Vec<Computer>,
    computer: Entity<Picker>,
    /// None until they have been read.
    folders: Option<Reply<Vec<Folder>>>,
    project: Entity<Picker>,
    reading: Task<()>,
    agent: Entity<AgentMenu>,
    text: Entity<TextareaState>,
    chooser: Entity<Chooser>,
    stage: Stage,
    /// How the last start ended, when that did not lead to its session: an error, or good to know.
    told: Option<Reply<String>>,
    /// The keyboard brought the cursor here, as in the follow-up box.
    ringed: bool,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Ended> for NewTask {}

impl NewTask {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let agent = cx.new(|cx| AgentMenu::new(shared.clone(), cx));
        let computer = cx.new(|cx| Picker::new("Computer", None, Vec::new(), None, window, cx));
        let project = cx.new(|cx| Picker::new("Project", Some("Find a project"), Vec::new(), None, window, cx));
        let draft = shared.drafts().text(DRAFT).to_string();
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 10).placeholder("Describe the task").submit_on_enter(true)
        });
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &text, window, cx));
        // With the chips that it had.
        let draft = chooser.read(cx).content(draft);
        text.update(cx, |text, cx| text.set_value(draft, window, cx));
        let watch = vec![
            cx.subscribe_in(&text, window, |this, text, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let text = text.read(cx).value().to_string();
                    if !text.is_empty() {
                        this.told = None;
                    }
                    this.shared.drafts().write(DRAFT, text);
                    this.shared.save_drafts(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { shift: false, .. } => this.start(window, cx),
                _ => {}
            }),
            cx.on_focus(&text.focus_handle(cx), window, |this, window, cx| {
                this.ringed = window.last_input_was_keyboard();
                cx.notify();
            }),
            cx.subscribe_in(&computer, window, |this, _, _: &Chosen, window, cx| {
                this.folders = None;
                this.read_folders(window, cx);
                this.chose(window, cx);
            }),
            cx.subscribe_in(&project, window, |this, _, _: &Chosen, window, cx| this.chose(window, cx)),
            cx.subscribe_in(&agent, window, |this, _, _: &Chosen, window, cx| this.chose(window, cx)),
            cx.observe(&agent, |_, _, cx| cx.notify()),
        ];
        let reading = Task::ready(());
        Self { shared, computers: Vec::new(), computer, folders: None, project, reading, agent, text, chooser, stage: Stage::Writing, told: None, ringed: false, _watch: watch }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    /// A menu was used: the choice is kept for the next task, and the cursor goes back to the text.
    fn chose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.told = None;
        let mut last = self.shared.last.borrow_mut();
        if let Some(computer) = self.computer.read(cx).chosen(cx) {
            last.computer = computer.clone();
            if let Some(folder) = self.folder(cx) {
                last.folders.insert(computer.clone(), (folder.project.clone(), folder.path.clone()));
            }
        }
        let keep = last.clone();
        cx.background_spawn(async move { keep.save() }).detach();
        // Later, because the menu takes the cursor first when it closes.
        cx.defer_in(window, |this, window, cx| this.focus(window, cx));
        cx.notify();
    }

    /// Looks again at which computers and projects there are.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let computers = self.shared.backend.computers();
        let chosen = self.computer.read(cx).chosen(cx).cloned().unwrap_or_else(|| self.shared.last.borrow().computer.clone());
        let id = if computers.iter().any(|c| c.id == chosen) { chosen } else { HERE.into() };
        let online = |all: &[Computer]| all.iter().find(|c| c.id == id).map(|c| c.online);
        // Asking another computer takes a while, so only when that can have a new answer.
        let new = id == HERE || online(&computers) != online(&self.computers);
        if computers != self.computers {
            let row = |c: &Computer| Choice {
                id: c.id.clone(),
                name: c.name.clone().into(),
                note: (!c.online).then(|| "Offline".into()),
                icon: Icon::new(assets::IconName::Laptop),
                disabled: !c.online,
            };
            let rows = computers.iter().map(row).collect::<Vec<_>>();
            self.computer.update(cx, |menu, cx| menu.offer(rows, Some(id), cx));
            self.computers = computers;
            cx.notify();
        }
        if new {
            self.read_folders(window, cx);
        }
    }

    fn read_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(computer) = self.computer.read(cx).chosen(cx).cloned() else { return };
        self.agent.update(cx, |agent, cx| agent.aim(computer.clone(), cx));
        let backend = self.shared.backend.clone();
        // This drops an earlier reading, which may be of another computer.
        self.reading = cx.spawn_in(window, async move |this, cx| {
            let asked = computer.clone();
            let folders = cx.background_spawn(async move { backend.folders(&asked) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.folders.as_ref() == Some(&folders) {
                    return;
                }
                let found = folders.as_deref().unwrap_or_default();
                let name = |f: &Folder| words::project(&f.project).to_string();
                let rows = found.iter().map(|f| {
                    let alone = found.iter().filter(|other| name(other) == name(f)).count() == 1;
                    Choice { id: f.path.clone(), name: name(f).into(), note: (!alone).then(|| f.path.clone().into()), icon: Icon::new(IconName::Folder), disabled: false }
                });
                let rows = rows.collect::<Vec<_>>();
                let kept = this.folder(cx).map(|f| (f.project.clone(), f.path.clone()));
                let last = kept.or_else(|| this.shared.last.borrow().folders.get(&computer).cloned());
                let chosen = task::recall(found, last.as_ref()).map(|f| f.path.clone());
                this.project.update(cx, |menu, cx| menu.offer(rows, chosen, cx));
                this.folders = Some(folders);
                cx.notify();
            });
        });
    }

    fn folder(&self, cx: &App) -> Option<&Folder> {
        let chosen = self.project.read(cx).chosen(cx)?;
        self.folders.as_ref()?.as_ref().ok()?.iter().find(|f| f.path == *chosen)
    }

    fn at(&self, cx: &App) -> Option<&Computer> {
        let chosen = self.computer.read(cx).chosen(cx)?;
        self.computers.iter().find(|c| c.id == *chosen)
    }

    fn with(&self, cx: &App) -> Agent {
        self.agent.read(cx).agent()
    }

    fn obstacle(&self, cx: &App) -> Option<String> {
        task::obstacle(self.at(cx)?, self.folders.as_ref()?, self.folder(cx).is_some(), &self.text.read(cx).value())
    }

    fn ready(&self, cx: &App) -> bool {
        let written = !self.text.read(cx).value().trim().is_empty();
        self.stage == Stage::Writing && written && self.folder(cx).is_some() && self.obstacle(cx).is_none()
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let (Some(computer), Some(folder)) = (self.at(cx), self.folder(cx)) else { return };
        let (agent, choice) = (self.with(cx), self.agent.read(cx).choice());
        let (computer, folder, text) = (computer.id.clone(), folder.clone(), self.text.read(cx).value().to_string());
        (self.stage, self.told) = (Stage::Starting, None);
        cx.notify();
        let (shared, named) = (self.shared.clone(), self.chooser.read(cx).named(cx));
        // Not in the drafts while it starts, or a window that is closed and opened again would offer it a second time.
        shared.drafts().write(DRAFT, String::new());
        shared.save_drafts(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (backend, path, task) = (shared.backend.clone(), folder.path, text.clone());
            let started = cx.background_spawn(async move { backend.start_task(&computer, agent, &path, &whole(&task, &named, |id| backend.mention(id))?, &choice) }).await;
            let runs = started.as_ref().map_or_else(|e| e.contains(RUNNING), |_| true);
            if !runs {
                shared.drafts().write(DRAFT, text);
                let _ = cx.update(|_, cx| shared.save_drafts(cx));
            }
            let stage = started.as_ref().map_or(Stage::Writing, |id| Stage::Started(id.clone()));
            let ended = this.update_in(cx, |this, window, cx| {
                match started {
                    Ok(_) => this.stage = stage,
                    Err(e) if runs => this.finish(Some(Ok(e)), window, cx),
                    Err(e) => (this.stage, this.told) = (stage, Some(Err(e))),
                }
                cx.emit(Ended);
                cx.notify();
                this.session().map(String::from)
            });
            let Ok(Some(id)) = ended else { return };
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session() == Some(&id) {
                    let (name, project) = (words::agent(Some(agent)).unwrap_or_default(), words::project(&folder.project));
                    let told = format!("{name} started in {project}. The session comes to the board as soon as it says something.");
                    this.finish(Some(Ok(told)), window, cx);
                    cx.emit(Ended);
                }
            });
        })
        .detach();
    }

    /// The session of the task that just started.
    pub fn session(&self) -> Option<&str> {
        if let Stage::Started(id) = &self.stage { Some(id) } else { None }
    }

    pub fn told(&self) -> Option<&Reply<String>> {
        self.told.as_ref()
    }

    /// The task runs and no longer belongs to this page.
    pub fn finish(&mut self, told: Option<Reply<String>>, window: &mut Window, cx: &mut Context<Self>) {
        (self.stage, self.told) = (Stage::Writing, told);
        self.text.update(cx, |text, cx| text.set_value("", window, cx));
        cx.notify();
    }

    /// What the person should know now, in the line of the agent.
    fn known(&self, cx: &App) -> Option<String> {
        let agent = words::agent(Some(self.with(cx))).unwrap_or_default();
        match &self.stage {
            Stage::Writing => self.obstacle(cx),
            Stage::Starting => {
                let there = self.at(cx).filter(|c| c.id != HERE).map(|c| format!(" on {}", c.name)).unwrap_or_default();
                Some(format!("Starting {agent}{there}. This can take half a minute."))
            }
            Stage::Started(_) => Some(format!("{agent} started. Its session opens in a moment.")),
        }
    }
}

impl Render for NewTask {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let computer = self.computer.read(cx).chosen(cx).cloned();
        let target = computer.zip(self.folder(cx)).map(|(computer, folder)| Target::Task { computer, project: words::project(&folder.project).into(), folder: folder.path.clone() });
        self.chooser.update(cx, |chooser, cx| chooser.aim(target, window, cx));
        let theme = cx.theme();
        let empty = match &self.folders {
            None => "Looking for projects",
            Some(Ok(folders)) if folders.is_empty() => "No project yet",
            Some(Ok(_)) => "Choose a project",
            // The line below says why there is none to choose.
            Some(Err(_)) => "Project",
        };
        let path = self.folder(cx).map(|f| SharedString::from(f.path.clone()));
        let busy = self.stage != Stage::Writing;
        let menus = h_flex()
            .p(theme::TIGHT)
            .gap(theme::TIGHT)
            .child(Picker::draw(&self.computer, "", Icon::new(assets::IconName::Laptop), None, busy, cx))
            .child(Picker::draw(&self.project, empty, Icon::new(IconName::Folder), path, busy, cx));

        let known_words = self.known(cx);
        let label = known_words.as_ref().map_or("Task".to_string(), |words| format!("Task. {words}"));
        let told = self.told.as_ref().map(|told| match told {
            Ok(good) => div().id("told").role(Role::Status).px(theme::ROW_SIDE).pt(theme::TIGHT).text_size(theme::SMALL).text_color(theme.muted_foreground).child(good.clone()),
            Err(why) => problem(why.clone(), cx).max_h(theme::QUEUE).overflow_y_scroll(),
        });
        let line = h_flex()
            .w_full()
            .gap(theme::TIGHT)
            .child(add_button(&self.chooser, !busy, cx))
            .child(AgentMenu::draw(&self.agent, busy, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme::SMALL)
                    .text_color(theme.muted_foreground)
                    .children(known_words.map(|words| known(words.clone(), words))),
            )
            .child(
                send_button("Start the task", self.ready(cx), cx)
                    .loading(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
            );
        let focused = self.text.focus_handle(cx).is_focused(window);
        let field = field(focused && self.ringed, cx)
            .children(told)
            .child(writing(&self.text, &self.chooser).aria_label(label).disabled(busy))
            .child(line);

        let heading = div().id("heading").role(Role::Heading).text_size(theme::HEADING).text_center().child("What needs doing?");
        let mark = icons::agentmind().with_size(theme::LOGO).text_color(theme.foreground);
        let above = v_flex().flex_none().h(window.viewport_size().height * 0.365).pb(theme::APART).justify_end().items_center().child(mark);
        v_flex()
            .id("new-task")
            .size_full()
            .child(header(div(), &self.shared, window, cx))
            .child(
                // A share of the window and not the middle of what is left, so it stays where it is while the box grows.
                v_flex().flex_1().min_h_0().overflow_hidden().child(above).child(heading.flex_none()),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .justify_center()
                    .px(theme::BESIDE)
                    .pb(theme::APART)
                    .child(v_flex().w_full().max_w(theme::MEASURE).child(shelf(cx).child(menus)).child(with_list(&self.chooser, field))),
            )
    }
}
