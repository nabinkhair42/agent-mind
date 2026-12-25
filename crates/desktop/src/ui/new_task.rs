//! The New task page: what to do, on which computer, in which project and with which agent.

use super::composer::chooser::{Chooser, Target, add_button, with_list};
use super::composer::{field, known, problem, send_button, shelf, tipped, writing};
use super::agent_menu::AgentMenu;
use super::picker::{Choice, Chosen, Picker};
use super::session_menu::{self, What};
use super::{Shared, header, icons, secret};
use crate::theme;
use agentmind_desktop::app::{App as Backend, Computer, HERE, RUNNING, Reply};
use agentmind_desktop::drafts::whole;
use agentmind_desktop::graph::{Agent, Folder, Session};
use agentmind_desktop::{task, words};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;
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
    /// The session that the task goes on from, as a copy. Its folder and its agent take the place of the menus.
    from: task::Origin,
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
        Self { shared, computers: Vec::new(), computer, folders: None, project, reading, agent, from: task::Origin::default(), text, chooser, stage: Stage::Writing, told: None, ringed: false, _watch: watch }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    /// Forks this session with the next task, or starts anew.
    pub fn go_on_from(&mut self, session: Option<Arc<Session>>) {
        // What the start of a plain task had to say stays readable for whoever comes back to it.
        if self.from.choose(session, self.stage != Stage::Writing) {
            self.told = None;
        }
    }

    /// Whether the text will go to a fork.
    pub fn forks(&self) -> bool {
        self.from.now.is_some()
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
                icon: icons::computer(c.id == HERE),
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

    fn with(&self, cx: &App) -> Option<Agent> {
        self.from.now.as_ref().map_or(Some(self.agent.read(cx).agent()), |session| session.agent)
    }

    fn obstacle(&self, cx: &App) -> Option<String> {
        if self.forks() {
            return task::too_long(&self.text.read(cx).value());
        }
        task::obstacle(self.at(cx)?, self.folders.as_ref()?, self.folder(cx).is_some(), &self.text.read(cx).value())
    }

    fn ready(&self, cx: &App) -> bool {
        let written = !self.text.read(cx).value().trim().is_empty();
        self.stage == Stage::Writing && written && (self.forks() || self.folder(cx).is_some()) && self.obstacle(cx).is_none()
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let Some(agent) = self.with(cx) else { return };
        let text = self.text.read(cx).value().to_string();
        type Begin = Box<dyn FnOnce(&Backend, &str) -> Reply<String> + Send>;
        let (project, begin): (String, Begin) = match (&self.from.now, self.at(cx), self.folder(cx)) {
            (Some(session), ..) => {
                let id = session.id.clone();
                (session.project.clone(), Box::new(move |backend, task| backend.fork(agent, &id, task)))
            }
            (None, Some(computer), Some(folder)) => {
                let (computer, folder, choice) = (computer.id.clone(), folder.clone(), self.agent.read(cx).choice());
                (folder.project, Box::new(move |backend, task| backend.start_task(&computer, agent, &folder.path, task, &choice)))
            }
            _ => return,
        };
        (self.stage, self.told) = (Stage::Starting, None);
        cx.notify();
        let (shared, named) = (self.shared.clone(), self.chooser.read(cx).named(cx));
        // Not in the drafts while it starts, or a window that is closed and opened again would offer it a second time.
        shared.drafts().write(DRAFT, String::new());
        shared.save_drafts(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (backend, task) = (shared.backend.clone(), text.clone());
            let started = cx.background_spawn(async move { begin(&backend, &whole(&task, &named, |id| backend.mention(id))?) }).await;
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
                    Err(e) => {
                        (this.stage, this.told) = (stage, Some(Err(e)));
                        this.from.ended(false);
                    }
                }
                cx.emit(Ended);
                cx.notify();
                this.session().map(String::from)
            });
            let Ok(Some(id)) = ended else { return };
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session() == Some(&id) {
                    let (name, project) = (words::agent(Some(agent)).unwrap_or_default(), words::project(&project));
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
        self.from.ended(true);
        self.text.update(cx, |text, cx| text.set_value("", window, cx));
        cx.notify();
    }

    /// What the person should know now, in the line of the agent.
    fn known(&self, cx: &App) -> Option<String> {
        let agent = words::agent(self.with(cx)).unwrap_or_default();
        let next = if self.from.next.is_some() { " Your fork comes next." } else { "" };
        match &self.stage {
            Stage::Writing => self.obstacle(cx),
            Stage::Starting => {
                let there = self.at(cx).filter(|c| c.id != HERE && !self.forks()).map(|c| format!(" on {}", c.name)).unwrap_or_default();
                Some(format!("Starting {agent}{there}. This can take half a minute.{next}"))
            }
            Stage::Started(_) => Some(format!("{agent} started. Its session {}.{next}", if next.is_empty() { "opens in a moment" } else { "comes to the board" })),
        }
    }

    /// In place of the menus: the session that this one goes on from, and a way to start anew.
    fn origin(&self, session: &Session, cx: &mut Context<Self>) -> Div {
        let quiet = cx.theme().muted_foreground;
        let title = secret::line("from", &session.title, cx);
        h_flex()
            .h(theme::CHIP + theme::TIGHT * 2.)
            .pl(theme::NEAR)
            .pr(theme::TIGHT)
            .gap(theme::CLOSE)
            .text_size(theme::BODY)
            .child(session_menu::face(What::Fork, &session.id, &self.shared).1.with_size(theme::SMALL_ICON).flex_none())
            .child(div().flex_none().text_color(quiet).child("Fork of"))
            .child(div().flex_1().min_w_0().child(title))
            .child(
                Button::new("no-fork")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label("Start a new task instead")
                    .tooltip("Start a new task instead")
                    .disabled(self.stage != Stage::Writing)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go_on_from(None);
                        this.focus(window, cx);
                        cx.notify();
                    })),
            )
    }
}

impl Render for NewTask {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let from = self.from.now.clone().map(|session| self.origin(&session, cx));
        let target = match &self.from.now {
            Some(session) => session.folder.as_ref().map(|folder| (HERE.to_string(), &session.project, folder.to_string_lossy().to_string())),
            None => self.computer.read(cx).chosen(cx).cloned().zip(self.folder(cx)).map(|(computer, folder)| (computer, &folder.project, folder.path.clone())),
        };
        let target = target.map(|(computer, project, folder)| Target::Task { computer, project: words::project(project).into(), folder });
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
            .child(Picker::draw(&self.computer, "", icons::computer(self.computer.read(cx).chosen(cx).is_none_or(|id| id == HERE)), None, busy, cx))
            .child(Picker::draw(&self.project, empty, Icon::new(IconName::Folder), path, busy, cx));

        let known_words = self.known(cx);
        let label = known_words.as_ref().map_or("Task".to_string(), |words| format!("Task. {words}"));
        let told = self.told.as_ref().map(|told| match told {
            Ok(good) => {
                let line = h_flex().h(theme::QUEUE_ROW).px(theme::NEAR).text_size(theme::SMALL).text_color(theme.muted_foreground);
                line.child(known(words::brief(good), good.clone())).into_any_element()
            }
            Err(why) => problem(why.clone(), cx).into_any_element(),
        });
        let line = h_flex()
            .w_full()
            .gap(theme::TIGHT)
            .child(add_button(&self.chooser, !busy, cx))
            .child(match &from {
                None => AgentMenu::draw(&self.agent, busy, cx).into_any_element(),
                Some(_) => {
                    let icon = icons::agent(self.with(cx)).with_size(theme::SMALL_ICON);
                    let name = words::agent(self.with(cx)).unwrap_or_default();
                    h_flex().flex_none().px(theme::CLOSE).gap(px(6.)).text_size(theme::SMALL).child(icon).child(name).into_any_element()
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme::SMALL)
                    .text_color(theme.muted_foreground)
                    .children(known_words.map(|whole| known(words::brief(&whole), whole))),
            )
            .child(
                tipped("Start the task", send_button("Start the task", self.ready(cx), cx)
                    .loading(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))),
            );
        let focused = self.text.focus_handle(cx).is_focused(window);
        let field = field(focused && self.ringed, cx)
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
                    .child(v_flex().w_full().max_w(theme::MEASURE).children(told).child(shelf(cx).child(from.unwrap_or(menus))).child(with_list(&self.chooser, field))),
            )
    }
}
