//! Starting a task: on which computer, in which project, with which agent, and what to do.

use super::Shared;
use crate::theme;
use agentmind_desktop::app::{Computer, HERE};
use agentmind_desktop::graph::{Agent, Folder};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::form::{Field, Form};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IndexPath, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;

const AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];

#[derive(Clone)]
struct Place(Computer);

impl SelectItem for Place {
    type Value = String;

    fn title(&self) -> SharedString {
        self.0.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.0.id
    }
}

#[derive(Clone)]
struct Project(Folder);

impl SelectItem for Project {
    type Value = String;

    fn title(&self) -> SharedString {
        words::project(&self.0.project).to_string().into()
    }

    fn value(&self) -> &String {
        &self.0.project
    }
}

/// Lives as long as the window, so closing the dialog keeps what was typed.
pub struct NewTask {
    shared: Shared,
    computer: Entity<SelectState<SearchableVec<Place>>>,
    project: Entity<SelectState<SearchableVec<Project>>>,
    /// None until they have been read.
    folders: Option<Result<Vec<Folder>, String>>,
    agent: usize,
    task: Entity<TextareaState>,
    starting: bool,
    error: Option<String>,
    _watch: Vec<Subscription>,
}

pub fn open(form: &Entity<NewTask>, project: Option<String>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    form.update(cx, |form, cx| form.read_folders(project, window, cx));
    let (form, first) = (form.clone(), Cell::new(true));
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            form.read(cx).task.focus_handle(cx).focus(window, cx);
        }
        let (starting, ready) = (form.read(cx).starting, form.read(cx).ready(cx));
        let start = form.clone();
        dialog.title("New task").w(theme::DIALOG_WIDTH).child(form.clone()).footer(
            DialogFooter::new()
                .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(
                    Button::new("start")
                        .primary()
                        .label(if starting { "Starting" } else { "Start task" })
                        .loading(starting)
                        .disabled(!ready)
                        .on_click(move |_, window, cx| start.update(cx, |form, cx| form.start(window, cx))),
                ),
        )
    });
}

impl NewTask {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let computers = shared.backend.computers().into_iter().map(Place).collect::<Vec<_>>();
        let computer = cx.new(|cx| SelectState::new(SearchableVec::new(computers), Some(IndexPath::new(0)), window, cx));
        let project = cx.new(|cx| SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true));
        let task = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 10).placeholder("Fix the total on the checkout page and add a test").submit_on_enter(true));
        let watch = vec![
            cx.subscribe_in(&task, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { shift: false, .. } => this.start(window, cx),
                _ => {}
            }),
            cx.observe(&project, |_, _, cx| cx.notify()),
            cx.subscribe_in(&computer, window, |this, _, _: &SelectEvent<SearchableVec<Place>>, window, cx| this.read_folders(None, window, cx)),
            // The buttons are drawn by the dialog, which only follows the window.
            cx.observe_self(|_, cx| cx.refresh_windows()),
        ];
        Self { shared, computer, project, folders: None, agent: 0, task, starting: false, error: None, _watch: watch }
    }

    fn read_folders(&mut self, project: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        let computers = backend.computers().into_iter().map(Place).collect::<Vec<_>>();
        let chosen = self.computer.read(cx).selected_value().filter(|id| computers.iter().any(|c| c.0.id == **id));
        let computer = chosen.cloned().unwrap_or_else(|| HERE.into());
        self.computer.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(computers), window, cx);
            select.set_selected_value(&computer, window, cx);
        });
        cx.spawn_in(window, async move |this, cx| {
            let asked = computer.clone();
            let folders = cx.background_spawn(async move { backend.folders(&asked) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.computer.read(cx).selected_value() != Some(&computer) {
                    return; // Another one was chosen meanwhile, or this one left the team.
                }
                let found = folders.as_deref().unwrap_or_default();
                let known = |name: &String| found.iter().any(|f| f.project == *name);
                let chosen = this.project.read(cx).selected_value().cloned();
                let chosen = project.or(chosen).filter(known).or_else(|| Some(found.first()?.project.clone()));
                let items = found.iter().cloned().map(Project).collect::<Vec<_>>();
                this.project.update(cx, |select, cx| {
                    select.set_items(SearchableVec::new(items), window, cx);
                    if let Some(chosen) = &chosen {
                        select.set_selected_value(chosen, window, cx);
                    }
                });
                this.folders = Some(folders);
                cx.notify();
            });
        })
        .detach();
    }

    fn folder(&self, cx: &App) -> Option<Folder> {
        let chosen = self.project.read(cx).selected_value()?.clone();
        self.folders.as_ref()?.as_ref().ok()?.iter().find(|f| f.project == chosen).cloned()
    }

    fn ready(&self, cx: &App) -> bool {
        !self.starting && self.folder(cx).is_some() && !self.task.read(cx).value().trim().is_empty()
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (true, Some(folder)) = (self.ready(cx), self.folder(cx)) else { return };
        let Some(computer) = self.computer.read(cx).selected_value().cloned() else { return };
        let (backend, agent, text) = (self.shared.backend.clone(), AGENTS[self.agent], self.task.read(cx).value().to_string());
        (self.starting, self.error) = (true, None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (path, task) = (folder.path, text.clone());
            let started = cx.background_spawn(async move { backend.start_task(&computer, agent, &path, &task) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.starting = false;
                let project = words::project(&folder.project).to_string();
                match started {
                    Ok(_) => {
                        // Words typed while it started belong to the next task.
                        if this.task.read(cx).value() == text {
                            this.task.update(cx, |task, cx| task.set_value("", window, cx));
                            window.close_dialog(cx);
                        }
                        window.push_notification(Notification::success(format!("Task started in {project}. It appears on the board in a few seconds.")), cx);
                    }
                    Err(e) => {
                        if !window.has_active_dialog(cx) {
                            window.push_notification(Notification::error(format!("The task in {project} did not start. Open New task to try again.")), cx);
                        }
                        this.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for NewTask {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let quiet = |text: String| div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(text);
        let below = match &self.folders {
            None => None,
            Some(Err(e)) => Some(div().text_size(theme::SMALL).text_color(theme::danger(theme)).child(format!("The projects cannot be read. {e}"))),
            Some(Ok(folders)) if folders.is_empty() => {
                Some(quiet("There is no project on this computer yet. Run Claude Code or Codex in a folder once, then it appears here.".into()))
            }
            Some(Ok(_)) => self.folder(cx).map(|f| quiet(f.path).truncate()),
        };
        let agents = RadioGroup::horizontal("agent")
            .selected_index(Some(self.agent))
            .on_change(cx.listener(|this, ix: &usize, _, cx| {
                this.agent = *ix;
                cx.notify();
            }))
            .children(AGENTS.map(|agent| {
                let name = words::agent(Some(agent)).unwrap_or_default();
                Radio::new(name).label(name)
            }));
        v_flex()
            .gap(theme::APART)
            .text_size(theme::BODY)
            .child(
                Form::new()
                    .child(Field::new().label("Computer").child(Select::new(&self.computer).accessibility_label("Computer").disabled(self.starting)))
                    .child(
                        Field::new().label("Project").child(
                            v_flex()
                                .w_full()
                                .gap(theme::TIGHT)
                                .child(
                                    Select::new(&self.project)
                                        .accessibility_label("Project")
                                        .placeholder("Choose a project")
                                        .search_placeholder("Find a project")
                                        .disabled(self.starting),
                                )
                                .children(below),
                        ),
                    )
                    .child(Field::new().label("Agent").child(agents))
                    .child(Field::new().label("Task").child(Textarea::new(&self.task).aria_label("Task").disabled(self.starting))),
            )
            .when_some(self.error.clone(), |d, e| {
                d.child(div().id("task-error").role(Role::Alert).text_color(theme::danger(theme)).child(format!("The task did not start. {e}")))
            })
    }
}
