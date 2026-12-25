//! The New task page: what to do, on which computer, in which project and with which agent.

use super::composer::{field, known, problem, send_button, shelf, writing};
use super::session_menu::{self, What};
use super::{Shared, header, icons, secret};
use crate::theme;
use agentmind_desktop::app::{App as Backend, Computer, HERE, RUNNING, Reply};
use agentmind_desktop::graph::{Agent, Folder, Session};
use agentmind_desktop::{task, words};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

const AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];

/// The key of an unsent task among the drafts. No session has it.
const DRAFT: &str = "new-task";

/// How long to wait for the first words of a session that has started. Another computer sends them a little later.
const PATIENCE: Duration = Duration::from_secs(30);

/// A row of one of the three menus.
#[derive(Clone)]
struct Choice {
    id: String,
    name: SharedString,
    /// Quiet words after the name.
    note: Option<SharedString>,
    disabled: bool,
}

impl SelectItem for Choice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &String {
        &self.id
    }

    fn disabled(&self) -> bool {
        self.disabled
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let note = self.note.clone().map(|note| div().flex_1().min_w_0().truncate().text_size(theme::SMALL).text_color(quiet).child(note));
        h_flex().w_full().min_w_0().gap(theme::CLOSE).child(div().min_w_0().truncate().child(self.name.clone())).children(note)
    }
}

type Menu = Entity<SelectState<SearchableVec<Choice>>>;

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
    computer: Menu,
    /// None until they have been read.
    folders: Option<Reply<Vec<Folder>>>,
    project: Menu,
    reading: Task<()>,
    agent: Menu,
    /// The session that the task goes on from, as a copy. Its folder and its agent take the place of the menus.
    from: task::Origin,
    text: Entity<TextareaState>,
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
        let agents = AGENTS.map(|agent| Choice {
            id: agent.name().into(),
            name: words::agent(Some(agent)).unwrap_or_default().into(),
            note: None,
            disabled: false,
        });
        let last = AGENTS.iter().position(|agent| agent.name() == shared.last.borrow().agent).unwrap_or(0);
        let agent = cx.new(|cx| SelectState::new(SearchableVec::new(agents), Some(IndexPath::new(last)), window, cx));
        let mut empty = |search| cx.new(|cx| SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(search));
        let (computer, project) = (empty(false), empty(true));
        let draft = shared.drafts.borrow().get(DRAFT).cloned().unwrap_or_default();
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 10).placeholder("Describe the task").submit_on_enter(true).default_value(draft)
        });
        let watch = vec![
            cx.subscribe_in(&text, window, |this, text, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let text = text.read(cx).value().to_string();
                    if !text.is_empty() {
                        this.told = None;
                    }
                    this.shared.drafts.borrow_mut().insert(DRAFT.into(), text);
                    cx.notify();
                }
                InputEvent::PressEnter { shift: false, .. } => this.start(window, cx),
                _ => {}
            }),
            cx.on_focus(&text.focus_handle(cx), window, |this, window, cx| {
                this.ringed = window.last_input_was_keyboard();
                cx.notify();
            }),
            cx.subscribe_in(&computer, window, |this, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                this.folders = None;
                this.read_folders(window, cx);
                this.chose(window, cx);
            }),
            cx.subscribe_in(&project, window, |this, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| this.chose(window, cx)),
            cx.subscribe_in(&agent, window, |this, _, _: &SelectEvent<SearchableVec<Choice>>, window, cx| this.chose(window, cx)),
        ];
        let reading = Task::ready(());
        Self { shared, computers: Vec::new(), computer, folders: None, project, reading, agent, from: task::Origin::default(), text, stage: Stage::Writing, told: None, ringed: false, _watch: watch }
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
        if let Some(agent) = self.agent.read(cx).selected_value() {
            last.agent = agent.clone();
        }
        if let Some(computer) = self.computer.read(cx).selected_value() {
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
        let chosen = self.computer.read(cx).selected_value().cloned().unwrap_or_else(|| self.shared.last.borrow().computer.clone());
        let id = if computers.iter().any(|c| c.id == chosen) { chosen } else { HERE.into() };
        let online = |all: &[Computer]| all.iter().find(|c| c.id == id).map(|c| c.online);
        // Asking another computer takes a while, so only when that can have a new answer.
        let new = id == HERE || online(&computers) != online(&self.computers);
        if computers != self.computers {
            let row = |c: &Computer| Choice { id: c.id.clone(), name: c.name.clone().into(), note: (!c.online).then(|| "Offline".into()), disabled: !c.online };
            let rows = computers.iter().map(row).collect::<Vec<_>>();
            self.computer.update(cx, |menu, cx| {
                menu.set_items(SearchableVec::new(rows), window, cx);
                if menu.selected_value() != Some(&id) {
                    menu.set_selected_value(&id, window, cx);
                }
            });
            self.computers = computers;
            cx.notify();
        }
        if new {
            self.read_folders(window, cx);
        }
    }

    fn read_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(computer) = self.computer.read(cx).selected_value().cloned() else { return };
        let backend = self.shared.backend.clone();
        // This drops an earlier reading, which may be of another computer.
        self.reading = cx.spawn_in(window, async move |this, cx| {
            let asked = computer.clone();
            let folders = cx.background_spawn(async move { backend.folders(&asked) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.folders.as_ref() == Some(&folders) {
                    return;
                }
                let found = folders.as_deref().unwrap_or_default();
                let name = |f: &Folder| words::project(&f.project).to_string();
                let rows = found.iter().map(|f| {
                    let alone = found.iter().filter(|other| name(other) == name(f)).count() == 1;
                    Choice { id: f.path.clone(), name: name(f).into(), note: (!alone).then(|| f.path.clone().into()), disabled: false }
                });
                let rows = rows.collect::<Vec<_>>();
                let kept = this.folder(cx).map(|f| (f.project.clone(), f.path.clone()));
                let last = kept.or_else(|| this.shared.last.borrow().folders.get(&computer).cloned());
                let chosen = task::recall(found, last.as_ref()).map(|f| f.path.clone());
                this.project.update(cx, |menu, cx| {
                    menu.set_items(SearchableVec::new(rows), window, cx);
                    if menu.selected_value() != chosen.as_ref() {
                        menu.set_selected_value(&chosen.unwrap_or_default(), window, cx);
                    }
                });
                this.folders = Some(folders);
                cx.notify();
            });
        });
    }

    fn folder(&self, cx: &App) -> Option<&Folder> {
        let chosen = self.project.read(cx).selected_value()?;
        self.folders.as_ref()?.as_ref().ok()?.iter().find(|f| f.path == *chosen)
    }

    fn at(&self, cx: &App) -> Option<&Computer> {
        let chosen = self.computer.read(cx).selected_value()?;
        self.computers.iter().find(|c| c.id == *chosen)
    }

    fn with(&self, cx: &App) -> Option<Agent> {
        if let Some(session) = &self.from.now {
            return session.agent;
        }
        self.agent.read(cx).selected_value().and_then(|name| Agent::named(name))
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
                let (computer, folder) = (computer.id.clone(), folder.clone());
                (folder.project, Box::new(move |backend, task| backend.start_task(&computer, agent, &folder.path, task)))
            }
            _ => return,
        };
        (self.stage, self.told) = (Stage::Starting, None);
        cx.notify();
        let shared = self.shared.clone();
        // Not in the drafts while it starts, or a window that is closed and opened again would offer it a second time.
        shared.drafts.borrow_mut().remove(DRAFT);
        cx.spawn_in(window, async move |this, cx| {
            let (backend, task) = (shared.backend.clone(), text.clone());
            let started = cx.background_spawn(async move { begin(&backend, &task) }).await;
            let runs = started.as_ref().map_or_else(|e| e.contains(RUNNING), |_| true);
            if !runs {
                shared.drafts.borrow_mut().insert(DRAFT.into(), text);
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

    fn menu(&self, name: &'static str, menu: &Menu, icon: Icon, empty: &'static str, window: &Window, cx: &App) -> Stateful<Div> {
        let theme = cx.theme();
        let (busy, chosen) = (self.stage != Stage::Writing, menu.read(cx).selected_value().is_some());
        let ringed = menu.focus_handle(cx).is_focused(window) && window.last_input_was_keyboard();
        let icon = icon.with_size(theme::SMALL_ICON).text_color(if chosen && !busy { theme.foreground } else { theme.muted_foreground });
        div()
            .id(name)
            .relative()
            .min_w_0()
            .h(theme::CHIP)
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(if ringed { theme.ring } else { transparent_black() })
            .when(!busy, |d| d.hover(|d| d.bg(theme.list_hover)))
            .child(div().absolute().left(theme::CLOSE).h_full().flex().items_center().child(icon))
            .child(
                Select::new(menu)
                    .accessibility_label(name)
                    .placeholder(empty)
                    .search_placeholder("Find a project")
                    .appearance(false)
                    .icon(Icon::empty())
                    .disabled(busy)
                    .menu_width(if *menu == self.project { theme::MENU } else { theme::SMALL_MENU })
                    .h(theme::CHIP - px(2.))
                    .pl(px(28.))
                    .pr(px(0.))
                    .py(px(0.))
                    .text_size(if *menu == self.agent { theme::SMALL } else { theme::BODY }),
            )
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
        let theme = cx.theme();
        let empty = match &self.folders {
            None => "Looking for projects",
            Some(Ok(folders)) if folders.is_empty() => "No project yet",
            Some(Ok(_)) => "Choose a project",
            // The line below says why there is none to choose.
            Some(Err(_)) => "Project",
        };
        let path = self.folder(cx).map(|f| SharedString::from(f.path.clone()));
        let project = self
            .menu("Project", &self.project, Icon::new(IconName::Folder), empty, window, cx)
            .when_some(path, |d, path| d.tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx)));
        let menus = h_flex()
            .p(theme::TIGHT)
            .gap(theme::TIGHT)
            .child(self.menu("Computer", &self.computer, Icon::new(assets::IconName::Laptop), "", window, cx))
            .child(project);

        let busy = self.stage != Stage::Writing;
        let known_words = self.known(cx);
        let label = known_words.as_ref().map_or("Task".to_string(), |words| format!("Task. {words}"));
        let told = self.told.as_ref().map(|told| match told {
            Ok(good) => div().id("told").role(Role::Status).px(theme::ROW_SIDE).pt(theme::TIGHT).text_size(theme::SMALL).text_color(theme.muted_foreground).child(good.clone()),
            Err(why) => problem(why.clone(), cx).max_h(theme::QUEUE).overflow_y_scroll(),
        });
        let line = h_flex()
            .w_full()
            .gap(theme::TIGHT)
            // Its icon stands below the first letter of the text.
            .child(match &from {
                None => self.menu("Agent", &self.agent, icons::agent(self.with(cx)), "", window, cx).flex_none().ml(theme::ROW_SIDE - theme::CLOSE - px(1.)).into_any_element(),
                Some(_) => {
                    let icon = icons::agent(self.with(cx)).with_size(theme::SMALL_ICON);
                    let name = words::agent(self.with(cx)).unwrap_or_default();
                    h_flex().flex_none().ml(theme::ROW_SIDE).mr(theme::CLOSE).gap(px(6.)).text_size(theme::SMALL).child(icon).child(name).into_any_element()
                }
            })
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
            .child(writing(&self.text).aria_label(label).disabled(busy))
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
                    .child(v_flex().w_full().max_w(theme::MEASURE).child(shelf(cx).child(from.unwrap_or(menus))).child(field)),
            )
    }
}
