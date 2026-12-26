//! The New task page: what to do, on which computer, in which project and with which agent.

use super::composer::chooser::{Chooser, Target, add_button, boxed, page, pictures_row, with_list};
use super::composer::{field, known, refused, send_button, shelf, tipped, writing};
use super::agent_menu::AgentMenu;
use super::parts;
use super::picker::{Choice, Chosen, Picker};
use super::session_menu::{self, What};
use super::{Shared, header, icons, secret};
use crate::theme;
use agentmind_desktop::app::{App as Backend, Computer, HERE, RUNNING, Reply};
use agentmind_desktop::drafts::whole;
use agentmind_desktop::graph::{Agent, Folder, Session};
use agentmind_desktop::{task, words};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The key of an unsent task among the drafts. No session has it.
const DRAFT: &str = "new-task";

/// The last row of the menu of projects. No folder has this name.
const OPEN: &str = "";

/// The choices of where to work.
const FOLDER: &str = "folder";
const WORKTREE: &str = "worktree";

const WHAT: &str = "A copy of the project with a branch of its own, so the agent does not work in your files. Your changes that are not committed come along when it begins at the branch you are on.";

/// How long the branches of a project are taken to be the same.
const SAME: Duration = Duration::from_secs(10);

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
    /// Folders without a session that the person opened here.
    opened: Vec<Folder>,
    opening: Task<()>,
    reading: Task<()>,
    /// Whether the task runs in the project's folder or in a new worktree.
    place: Entity<Picker>,
    /// The branch that a new worktree begins on.
    start: Entity<Picker>,
    /// The project whose branches were read last, and when. There are none for one without git.
    branches: Option<(String, Instant, Vec<String>)>,
    looking: Task<()>,
    agent: Entity<AgentMenu>,
    /// The session that the task goes on from, as a copy. Its folder and its agent take the place of the menus.
    from: task::Origin,
    /// Chosen while a task starts: the session that another agent goes on with after that.
    over: Option<(Arc<Session>, Agent)>,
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
        let computer = cx.new(|cx| Picker::new("Device", None, Vec::new(), None, window, cx));
        let project = cx.new(|cx| Picker::new("Project", Some("Find a project"), Vec::new(), None, window, cx));
        let places = [(FOLDER, "This folder", IconName::Folder.into()), (WORKTREE, "New worktree", Icon::new(assets::IconName::FolderGit2))];
        let places = places.map(|(id, name, icon)| Choice { id: id.into(), name: name.into(), note: None, icon, disabled: false });
        let place = cx.new(|cx| Picker::new("Work in", None, places.to_vec(), Some(FOLDER.into()), window, cx));
        let start = cx.new(|cx| Picker::new("Begin at branch", Some("Find a branch"), Vec::new(), None, window, cx));
        let draft = shared.drafts().text(DRAFT).to_string();
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 10).placeholder("Describe the task").submit_on_enter(true)
        });
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &text, window, cx));
        // With the chips that it had.
        let (draft, _) = chooser.update(cx, |chooser, cx| chooser.show(&draft, cx));
        text.update(cx, |text, cx| text.set_value(draft, window, cx));
        let watch = vec![
            cx.subscribe_in(&text, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let text = this.chooser.read(cx).whole(cx);
                    if !text.is_empty() {
                        this.told = None;
                    }
                    // A task that starts is no draft, also when a picture was read only now.
                    if this.stage == Stage::Writing {
                        this.shared.drafts().write(DRAFT, text);
                        this.shared.save_drafts(cx);
                    }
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
            cx.subscribe_in(&project, window, |this, menu, _: &Chosen, window, cx| {
                if menu.read(cx).chosen(cx).is_some_and(|id| id == OPEN) { this.open_folder(window, cx) } else { this.chose(window, cx) }
            }),
            cx.subscribe_in(&place, window, |this, _, _: &Chosen, window, cx| this.chose(window, cx)),
            cx.subscribe_in(&start, window, |this, _, _: &Chosen, window, cx| this.chose(window, cx)),
            cx.subscribe_in(&agent, window, |this, menu, _: &Chosen, window, cx| {
                this.keep(cx);
                // It goes on with the models.
                if !menu.read(cx).is_open(cx) {
                    this.later(window, cx);
                }
            }),
            cx.observe(&agent, |_, _, cx| cx.notify()),
        ];
        let reading = Task::ready(());
        Self { shared, computers: Vec::new(), computer, folders: None, project, opened: Vec::new(), opening: Task::ready(()), reading, place, start, branches: None, looking: Task::ready(()), agent, from: task::Origin::default(), over: None, text, chooser, stage: Stage::Writing, told: None, ringed: false, _watch: watch }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    /// Copies this session with the next task, or starts anew.
    pub fn go_on_from(&mut self, from: Option<task::Source>) {
        self.over = None;
        // What the start of a plain task had to say stays readable for whoever comes back to it.
        if self.from.choose(from, self.stage != Stage::Writing) {
            self.told = None;
        }
    }

    /// Fills the page for another agent that goes on with the work of this session, in the same folder. The person sends it.
    pub fn hand_over(&mut self, session: Arc<Session>, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        self.go_on_from(None);
        if self.starts() {
            self.over = Some((session, agent));
            return cx.notify();
        }
        let Some(path) = session.folder.as_ref().map(|folder| folder.to_string_lossy().into_owned()) else { return };
        self.told = None;
        self.agent.update(cx, |menu, cx| menu.turn_to(agent, cx));
        self.computer.update(cx, |menu, cx| menu.choose(HERE, cx));
        self.place.update(cx, |menu, cx| menu.choose(FOLDER, cx));
        // The list is read again, and has this folder then, also when it is a worktree.
        self.folders = None;
        self.project.update(cx, |menu, cx| menu.offer(Vec::new(), None, cx));
        self.shared.last.borrow_mut().folders.insert(HERE.into(), (session.project.clone(), path.clone()));
        self.opened.push(Folder { project: session.project.clone(), path });
        self.read_folders(window, cx);

        let before = self.shared.drafts().handed.take().map(|handed| handed.name);
        let held = self.chooser.read(cx).whole(cx);
        let name = self.chooser.update(cx, |chooser, cx| chooser.hand_over(&session, cx));
        let text = task::go_on_with(&name, &held, before.as_deref());
        let caret = text.find('\n').unwrap_or(text.len());
        let (content, _) = self.chooser.update(cx, |chooser, cx| chooser.show(&text, cx));
        self.text.update(cx, |field, cx| {
            field.set_value(content, window, cx);
            field.set_selected_range(caret..caret, cx);
        });
        self.shared.drafts().write(DRAFT, text);
        self.shared.save_drafts(cx);
        cx.notify();
    }

    /// What waits for the start that goes on now to end, for the line of the agent.
    pub fn next(&self) -> Option<&'static str> {
        if self.over.is_some() { Some(" The session you continue comes next.") } else { self.from.next.as_ref().map(|from| if from.at.is_some() { " Your branch comes next." } else { " Your fork comes next." }) }
    }

    /// Whether the text goes to a fork.
    fn forks(&self) -> bool {
        self.from.now.is_some()
    }

    /// A menu was used: the choice is kept for the next task, and the cursor goes back to the text.
    fn chose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep(cx);
        self.later(window, cx);
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.told = None;
        let mut last = self.shared.last.borrow_mut();
        if let Some(computer) = self.computer.read(cx).chosen(cx) {
            last.computer = computer.clone();
            if let Some(folder) = self.folder(cx) {
                last.folders.insert(computer.clone(), (folder.project.clone(), folder.path.clone()));
            }
        }
        let keep = last.clone();
        drop(last);
        self.read_branches(cx);
        cx.background_spawn(async move { keep.save() }).detach();
        cx.notify();
    }

    /// Gives the cursor back later, because the menu takes it first when it closes.
    fn later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, window, cx| this.focus(window, cx));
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
                note: (!c.online).then(|| if self.shared.backend.link(&c.id).apart() { "Not connected" } else { "Offline" }.into()),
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
                let folders = if computer == HERE { folders.map(|all| task::with_opened(all, &this.opened)) } else { folders };
                if this.folders.as_ref() == Some(&folders) {
                    return this.read_branches(cx);
                }
                this.offer(&computer, folders, cx);
                cx.notify();
            });
        });
    }

    /// Fills the menu of projects. The choice stays, or it is the last one.
    fn offer(&mut self, computer: &str, folders: Reply<Vec<Folder>>, cx: &mut Context<Self>) {
        let found = folders.as_deref().unwrap_or_default();
        let name = |f: &Folder| words::project(&f.project).to_string();
        let rows = found.iter().map(|f| {
            let alone = found.iter().filter(|other| name(other) == name(f)).count() == 1;
            Choice { id: f.path.clone(), name: name(f).into(), note: (!alone).then(|| f.path.clone().into()), icon: Icon::new(IconName::Folder), disabled: false }
        });
        let open = Choice { id: OPEN.into(), name: "Open folder…".into(), note: None, icon: Icon::new(IconName::FolderOpen), disabled: false };
        let rows = rows.chain((computer == HERE && folders.is_ok()).then_some(open)).collect::<Vec<_>>();
        let kept = self.folder(cx).map(|f| (f.project.clone(), f.path.clone()));
        let last = kept.or_else(|| self.shared.last.borrow().folders.get(computer).cloned());
        let chosen = task::recall(found, last.as_ref()).map(|f| f.path.clone());
        self.project.update(cx, |menu, cx| menu.offer(rows, chosen, cx));
        self.folders = Some(folders);
        self.read_branches(cx);
    }

    /// Lets the person choose any folder of this computer, with the dialog of the system.
    fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The row is no project, so the one before stays chosen meanwhile.
        if let Some(folders) = self.folders.clone() {
            self.offer(HERE, folders, cx);
        }
        let asked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        self.opening = cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = asked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(paths) => {
                        let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else { return this.focus(window, cx) };
                        this.take_folder(&path, cx);
                        this.chose(window, cx);
                    }
                    Err(why) => this.told = Some(Err(format!("The dialog for a folder did not open. {why:#}"))),
                }
                cx.notify();
            });
        });
    }

    fn take_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        // Another computer can have been chosen while the dialog was open.
        let here = self.computer.read(cx).chosen(cx).is_some_and(|id| id == HERE);
        let Some(Ok(folders)) = self.folders.clone().filter(|_| here) else { return };
        let project = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        self.opened.push(Folder { project, path: path.to_string_lossy().into_owned() });
        let folders = task::with_opened(folders, &self.opened);
        let Some(folder) = folders.iter().find(|f| Path::new(&f.path) == path).cloned() else { return };
        self.shared.last.borrow_mut().folders.insert(HERE.into(), (folder.project, folder.path));
        // Not the one that was chosen before.
        self.project.update(cx, |menu, cx| menu.offer(Vec::new(), None, cx));
        self.offer(HERE, Ok(folders), cx);
    }

    /// Asks git which branches the chosen project has, when it is on this computer.
    fn read_branches(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder(cx).filter(|_| self.computer.read(cx).chosen(cx).is_some_and(|id| id == HERE)).map(|f| f.path.clone());
        let Some(folder) = folder else {
            (self.branches, self.looking) = (None, Task::ready(()));
            return;
        };
        let same = self.branches.as_ref().filter(|(of, ..)| *of == folder);
        if same.is_some_and(|(_, at, _)| at.elapsed() < SAME) {
            return;
        }
        if same.is_none() {
            self.branches = None;
        }
        let backend = self.shared.backend.clone();
        self.looking = cx.spawn(async move |this, cx| {
            let asked = folder.clone();
            let found = cx.background_spawn(async move { backend.starts(&asked) }).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let again = this.branches.as_ref().is_some_and(|(of, ..)| *of == folder);
                let kept = this.start.read(cx).chosen(cx).filter(|name| again && found.contains(name)).cloned();
                let row = |(ix, name): (usize, &String)| Choice {
                    id: name.clone(),
                    name: words::branch(name).into(),
                    note: (ix == 0).then(|| "checked out".into()),
                    icon: Icon::new(assets::IconName::GitBranch),
                    disabled: false,
                };
                let (rows, chosen) = (found.iter().enumerate().map(row).collect(), kept.or_else(|| found.first().cloned()));
                this.start.update(cx, |menu, cx| menu.offer(rows, chosen, cx));
                this.branches = Some((folder, Instant::now(), found));
                cx.notify();
            });
        });
    }

    /// The branch that the task's own worktree begins on. None when it runs in the project's folder.
    fn starts_at<'a>(&self, cx: &'a App) -> Option<&'a String> {
        let apart = self.place.read(cx).chosen(cx).is_some_and(|place| place == WORKTREE) && self.has_branches();
        self.start.read(cx).chosen(cx).filter(|_| apart)
    }

    fn has_branches(&self) -> bool {
        self.branches.as_ref().is_some_and(|(_, _, found)| !found.is_empty())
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
        self.from.now.as_ref().map_or(Some(self.agent.read(cx).agent()), |from| from.session.agent)
    }

    fn obstacle(&self, cx: &App) -> Option<String> {
        let text = self.chooser.read(cx).whole(cx);
        if self.forks() {
            return task::too_long(&text);
        }
        task::obstacle(self.at(cx)?, self.folders.as_ref()?, self.folder(cx).is_some(), &text)
    }

    fn ready(&self, cx: &App) -> bool {
        let chooser = self.chooser.read(cx);
        let written = !chooser.whole(cx).trim().is_empty() && !chooser.adding();
        self.stage == Stage::Writing && written && (self.forks() || self.folder(cx).is_some()) && self.obstacle(cx).is_none()
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let Some(agent) = self.with(cx) else { return };
        let text = self.chooser.read(cx).whole(cx);
        type Begin = Box<dyn FnOnce(&Backend, &str) -> Reply<String> + Send>;
        let (project, begin): (String, Begin) = match (&self.from.now, self.at(cx), self.folder(cx)) {
            (Some(task::Source { session, at }), ..) => {
                let (id, at) = (session.id.clone(), at.clone());
                (session.project.clone(), Box::new(move |backend, task| backend.fork(agent, &id, at.as_deref(), task)))
            }
            (None, Some(computer), Some(folder)) => {
                let (computer, folder, choice) = (computer.id.clone(), folder.clone(), self.agent.read(cx).choice());
                let start = self.starts_at(cx).cloned();
                (folder.project, Box::new(move |backend, task| match start {
                    Some(start) => backend.start_in_worktree(agent, &folder.path, &start, task, &choice),
                    None => backend.start_task(&computer, agent, &folder.path, task, &choice),
                }))
            }
            _ => return,
        };
        (self.stage, self.told) = (Stage::Starting, None);
        cx.notify();
        let (shared, named, here) = (self.shared.clone(), self.chooser.read(cx).named(cx), !self.chooser.read(cx).away());
        let handed = shared.drafts().handed.as_ref().map(|handed| handed.id.clone());
        // Not in the drafts while it starts, or a window that is closed and opened again would offer it a second time.
        shared.drafts().write(DRAFT, String::new());
        shared.save_drafts(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (backend, task) = (shared.backend.clone(), text.clone());
            let started = cx.background_spawn(async move { begin(&backend, &whole(&task, &named, |id| if handed.as_deref() == Some(id) { backend.hand_over(id, task.len()) } else { backend.mention(id, here) })?) }).await;
            let runs = started.as_ref().map_or_else(|e| e.contains(RUNNING), |_| true);
            if runs {
                shared.drafts().handed = None;
            } else {
                shared.drafts().write(DRAFT, text);
                let _ = cx.update(|_, cx| shared.save_drafts(cx));
            }
            let stage = started.as_ref().map_or(Stage::Writing, |id| Stage::Started(id.clone()));
            let ended = this.update_in(cx, |this, window, cx| {
                if runs {
                    this.agent.update(cx, |menu, cx| menu.started(cx));
                }
                match started {
                    Ok(_) => this.stage = stage,
                    Err(e) if runs => this.finish(Some(Ok(e)), window, cx),
                    Err(e) => {
                        (this.stage, this.told) = (stage, Some(Err(e)));
                        this.from.ended(false);
                        // The text that did not go out stays as it is.
                        this.over = None;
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

    pub fn starts(&self) -> bool {
        self.stage != Stage::Writing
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
        self.chooser.update(cx, |chooser, cx| chooser.show("", cx));
        self.text.update(cx, |text, cx| text.set_value("", window, cx));
        if let Some((session, agent)) = self.over.take() {
            self.hand_over(session, agent, window, cx);
        }
        cx.notify();
    }

    /// What the person should know now, in the line of the agent.
    fn known(&self, cx: &App) -> Option<String> {
        let agent = words::agent(self.with(cx)).unwrap_or_default();
        let next = self.next().unwrap_or_default();
        match &self.stage {
            Stage::Writing => self.chooser.read(cx).note().map(String::from).or_else(|| self.obstacle(cx)),
            Stage::Starting => {
                let there = self.at(cx).filter(|c| c.id != HERE && !self.forks()).map(|c| format!(" on {}", c.name)).unwrap_or_default();
                Some(format!("Starting {agent}{there}. This can take half a minute.{next}"))
            }
            Stage::Started(_) => Some(format!("{agent} started. Its session {}.{next}", if next.is_empty() { "opens in a moment" } else { "comes to the board" })),
        }
    }

    /// In place of the menus: the session that this one goes on from, and a way to start anew.
    fn origin(&self, task::Source { session, at }: &task::Source, cx: &mut Context<Self>) -> Div {
        let quiet = cx.theme().muted_foreground;
        let title = secret::line("from", &session.title, cx);
        h_flex()
            .h(theme::CHIP + theme::TIGHT * 2.)
            .pl(theme::NEAR)
            .pr(theme::TIGHT)
            .gap(theme::CLOSE)
            .text_size(theme::BODY)
            .child(session_menu::face(What::Fork, &session.id, &self.shared).1.with_size(theme::SMALL_ICON).flex_none())
            .child(div().flex_none().text_color(quiet).child(if at.is_some() { "Branch of" } else { "Fork of" }))
            .child(div().flex_1().min_w_0().child(title))
            .child(
                parts::icon("no-fork", IconName::Close, "Start a new task instead")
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
        let from = self.from.now.clone().map(|from| self.origin(&from, cx));
        let target = match &self.from.now {
            Some(task::Source { session, .. }) => session.folder.as_ref().map(|folder| (HERE.to_string(), &session.project, folder.to_string_lossy().to_string())),
            None => self.computer.read(cx).chosen(cx).cloned().zip(self.folder(cx)).map(|(computer, folder)| (computer, &folder.project, folder.path.clone())),
        };
        let target = target.map(|(computer, project, folder)| Target::Task { computer, project: words::project(project).into(), folder });
        self.chooser.update(cx, |chooser, cx| chooser.aim(target, window, cx));
        let theme = cx.theme();
        let empty = match &self.folders {
            None => "Looking for projects",
            Some(Ok(folders)) if folders.is_empty() => if self.computer.read(cx).chosen(cx).is_some_and(|id| id == HERE) { "Choose a folder" } else { "No project yet" },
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
            .child(Picker::draw(&self.project, empty, Icon::new(IconName::Folder), path, busy, cx))
            // Last in the row, so nothing moves when git has answered.
            .when(self.has_branches(), |d| {
                let apart = self.starts_at(cx);
                let icon = if apart.is_some() { Icon::new(assets::IconName::FolderGit2) } else { Icon::new(IconName::FolderOpen) };
                d.child(Picker::draw(&self.place, "", icon, apart.map(|_| WHAT.into()), busy, cx))
                    .when(apart.is_some(), |d| d.child(Picker::draw(&self.start, "Branch", Icon::new(assets::IconName::GitBranch), None, busy, cx)))
            });

        let known_words = self.known(cx);
        let label = known_words.as_ref().map_or("Task".to_string(), |words| format!("Task. {words}"));
        let told = self.told.as_ref().map(|told| match told {
            Ok(good) => {
                let line = h_flex().h(theme::QUEUE_ROW).px(theme::NEAR).text_size(theme::SMALL).text_color(theme.muted_foreground);
                line.child(known(words::brief(good), good.clone())).into_any_element()
            }
            Err(why) => {
                let here = self.at(cx).is_some_and(|computer| computer.id == HERE);
                let folder = self.folder(cx).filter(|_| here).map(|folder| PathBuf::from(&folder.path));
                refused(why.clone(), folder, cx).into_any_element()
            }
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
            .children(from.is_none().then(|| AgentMenu::draw_mode(&self.agent, busy, cx)).flatten())
            .child(
                tipped("Start the task", send_button("Start the task", self.ready(cx), cx)
                    .loading(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))),
            );
        let focused = self.text.focus_handle(cx).is_focused(window);
        let field = boxed(&self.chooser, !busy, field(focused && self.ringed, cx), cx)
            .children(pictures_row(&self.chooser, !busy, window, cx))
            .child(writing(&self.text, &self.chooser, !busy).aria_label(label).disabled(busy))
            .child(line);

        let heading = div().id("heading").role(Role::Heading).text_size(theme::HEADING).text_center().child("What needs doing?");
        let mark = icons::agentmind().with_size(theme::LOGO).text_color(theme.foreground);
        // A share of the window and not the middle of what is left, so the question stays where it is while the box grows.
        let above = v_flex().min_h_0().h(window.viewport_size().height * 0.33).pb(theme::APART).justify_end().items_center().child(mark);
        let task = v_flex().w_full().max_w(theme::MEASURE).on_prepaint(|_, window, cx| parts::keep_clear(None, window, cx));
        // What it says comes below the box, so nothing moves.
        let task = task.child(shelf(cx).child(from.unwrap_or(menus))).child(with_list(&self.chooser, field)).children(told);
        page(&self.chooser, !busy, v_flex())
            .id("new-task")
            .size_full()
            .child(header(div(), &self.shared, window, cx))
            .child(
                v_flex().flex_1().min_h_0().px(theme::BESIDE).pb(theme::APART).child(above).child(heading.flex_none()).child(h_flex().flex_none().w_full().justify_center().pt(theme::BESIDE).child(task)),
            )
    }
}
