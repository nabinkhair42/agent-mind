mod drawn;
mod place;
mod start;
mod wish;

use super::agent_menu::AgentMenu;
use super::composer::chooser::Chooser;
use super::picker::{Choice, Chosen, Picker};
use super::{Shared, icons};
use agentmind_desktop::app::{Computer, HERE, Reply};
use agentmind_desktop::graph::{Agent, Folder, Session};
use agentmind_desktop::task;
use gpui_kit::component::IconName;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wish::Wished;

/// The key of an unsent task among the drafts and the terminals. No session has it.
pub const DRAFT: &str = "new-task";

/// The first row of the menu of projects. No folder has this name.
const OPEN: &str = "";

const FOLDER: &str = "folder";
const WORKTREE: &str = "worktree";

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

/// `names` is empty for a project without git.
struct Branches {
    folder: String,
    read: Instant,
    names: Vec<String>,
}

/// Lives as long as the window, so leaving the page keeps what was typed and what is starting.
pub struct NewTask {
    shared: Shared,
    computers: Vec<Computer>,
    computer: Entity<Picker>,
    folders: Option<Reply<Vec<Folder>>>,
    project: Entity<Picker>,
    /// Folders without a session that the person opened here.
    opened: Vec<Folder>,
    opening: Task<()>,
    reading: Task<()>,
    place: Entity<Picker>,
    start: Entity<Picker>,
    branches: Option<Branches>,
    looking: Task<()>,
    agent: Entity<AgentMenu>,
    /// Its folder and its agent take the place of the menus.
    from: task::Origin,
    /// Chosen while a task starts: the session that another agent goes on with after that.
    over: Option<(Arc<Session>, Agent)>,
    /// The same for a project, the name of the other computer it is on, and the id of a wish.
    within: Option<(String, Option<String>, Option<String>)>,
    /// In the box instead of the draft.
    wish: Option<Wished>,
    text: Entity<TextareaState>,
    chooser: Entity<Chooser>,
    stage: Stage,
    /// How the last start ended, when that did not lead to its session: an error, or good to know.
    told: Option<Reply<String>>,
    narrow: bool,
    /// The keyboard brought the cursor here, as in the follow-up box.
    ringed: bool,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Ended> for NewTask {}

impl NewTask {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let agent = cx.new(|cx| AgentMenu::new(shared.clone(), cx));
        let computer = cx.new(|cx| Picker::new("Device", None, Vec::new(), None, window, cx));
        let project =
            cx.new(|cx| Picker::new("Project", Some("Find a project"), Vec::new(), None, window, cx).keeps(OPEN, cx));
        let places = vec![
            Choice::new(FOLDER, "This folder", IconName::Folder),
            Choice::new(WORKTREE, "New worktree", assets::IconName::FolderGit2),
        ];
        let place = cx.new(|cx| Picker::new("Work in", None, places, Some(FOLDER.into()), window, cx));
        let start = cx.new(|cx| Picker::new("Begin at branch", Some("Find a branch"), Vec::new(), None, window, cx));
        let draft = shared.drafts().text(DRAFT).to_string();
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 10).placeholder("Describe the task").submit_on_enter(true)
        });
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &text, window, cx));
        let (draft, _) = chooser.update(cx, |chooser, cx| chooser.show(&draft, cx));
        text.update(cx, |text, cx| text.set_value(draft, window, cx));
        let watch = vec![
            cx.subscribe_in(&text, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if !this.chooser.read(cx).whole(cx).is_empty() {
                        this.told = None;
                    }
                    let typed = this.chooser.update(cx, |chooser, cx| chooser.typed(cx));
                    // A task that starts is no draft, also when a picture was read only now.
                    if this.stage == Stage::Writing {
                        if this.wish.is_some() {
                            this.save_wish_soon(window, cx);
                        } else if let Some(text) = typed {
                            this.shared.drafts().write(DRAFT, text);
                            this.shared.save_drafts(cx);
                        }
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
                if menu.read(cx).chosen(cx).is_some_and(|id| id == OPEN) {
                    this.open_folder(window, cx)
                } else {
                    this.chose(window, cx)
                }
            }),
            cx.subscribe_in(&place, window, |this, _, _: &Chosen, window, cx| this.chose(window, cx)),
            cx.subscribe_in(&start, window, |this, _, _: &Chosen, window, cx| this.chose(window, cx)),
            cx.subscribe_in(&agent, window, |this, menu, _: &Chosen, window, cx| {
                this.keep(cx);
                if !menu.read(cx).is_open(cx) {
                    this.later(window, cx);
                }
            }),
            cx.observe(&agent, |_, _, cx| cx.notify()),
            cx.observe_in(&shared.wishes, window, |this, _, window, cx| this.follow_wish(window, cx)),
        ];
        let reading = Task::ready(());
        Self {
            shared,
            computers: Vec::new(),
            computer,
            folders: None,
            project,
            opened: Vec::new(),
            opening: Task::ready(()),
            reading,
            place,
            start,
            branches: None,
            looking: Task::ready(()),
            agent,
            from: task::Origin::default(),
            over: None,
            within: None,
            wish: None,
            text,
            chooser,
            stage: Stage::Writing,
            told: None,
            narrow: false,
            ringed: false,
            _watch: watch,
        }
    }

    #[cfg(test)]
    pub fn words(&self, cx: &App) -> String {
        self.chooser.read(cx).whole(cx)
    }

    #[cfg(test)]
    pub fn choose_made_up(&mut self, computer: &str, project: &str, path: &str, cx: &mut Context<Self>) {
        self.reading = Task::ready(());
        self.folders = Some(Ok(vec![Folder { project: project.into(), path: path.into() }]));
        for (menu, id) in [(&self.computer, computer), (&self.project, path)] {
            menu.update(cx, |menu, cx| menu.choose(id, cx));
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    pub fn go_on_from(&mut self, from: Option<task::Source>, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_wish(window, cx);
        (self.over, self.within) = (None, None);
        // What the start of a plain task had to say stays readable for whoever comes back to it.
        if self.from.choose(from, self.stage != Stage::Writing) {
            self.told = None;
        }
    }

    /// Fills the page for another agent, in the same folder. The person sends it.
    pub fn hand_over(&mut self, session: Arc<Session>, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        self.go_on_from(None, window, cx);
        if self.starts() {
            self.over = Some((session, agent));
            return cx.notify();
        }
        let Some(path) = session.folder.as_ref().map(|folder| folder.to_string_lossy().into_owned()) else { return };
        self.told = None;
        self.agent.update(cx, |menu, cx| menu.turn_to(agent, cx));
        self.computer.update(cx, |menu, cx| menu.choose(HERE, cx));
        self.place.update(cx, |menu, cx| menu.choose(FOLDER, cx));
        // The list has this folder then, also when it is a worktree.
        self.opened.push(Folder { project: session.own_project().into(), path: path.clone() });
        self.turn_to(HERE, session.own_project().into(), path, window, cx);

        self.chooser.update(cx, |chooser, cx| chooser.settle(cx));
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

    /// `on` is the name of the other computer that has it. `wish` is the id of the one whose words the box gets.
    pub fn begin_in(
        &mut self,
        project: String,
        on: Option<String>,
        wish: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_on_from(None, window, cx);
        if self.starts() {
            self.within = Some((project, on, wish));
            return cx.notify();
        }
        self.told = None;
        let computers = self.shared.backend.computers();
        let there = computers.iter().find(|c| c.online && c.id != HERE && on.as_ref() == Some(&c.name));
        let computer = there.map_or(HERE, |c| &c.id);
        self.computer.update(cx, |menu, cx| menu.choose(computer, cx));
        self.turn_to(computer, project, String::new(), window, cx);
        self.wish = wish.and_then(|id| self.shared.wishes.read(cx).get(&id).cloned()).map(Wished::new);
        if self.wish.is_some() {
            self.fill(window, cx);
        }
        cx.notify();
    }

    /// Without a path the project is known by its name.
    fn turn_to(&mut self, computer: &str, project: String, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.folders = None;
        self.project.update(cx, |menu, cx| menu.offer(Vec::new(), None, cx));
        self.shared.last.borrow_mut().folders.insert(computer.into(), (project, path));
        self.read_folders(window, cx);
    }

    /// What waits for the start that goes on now to end, for the line of the agent.
    pub fn next(&self) -> Option<&'static str> {
        if self.over.is_some() {
            Some(" The session you continue comes next.")
        } else if self.within.is_some() {
            Some(" Your new task comes next.")
        } else {
            self.from
                .next
                .as_ref()
                .map(|from| if from.at.is_some() { " Your branch comes next." } else { " Your fork comes next." })
        }
    }

    fn forks(&self) -> bool {
        self.from.now.is_some()
    }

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
        let save = last.save();
        drop(last);
        self.read_branches(cx);
        cx.background_spawn(async move { save() }).detach();
        cx.notify();
    }

    /// Gives the cursor back later, because the menu takes it first when it closes.
    fn later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, window, cx| this.focus(window, cx));
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let computers = self.shared.backend.computers();
        let chosen =
            self.computer.read(cx).chosen(cx).cloned().unwrap_or_else(|| self.shared.last.borrow().computer.clone());
        let id = if computers.iter().any(|c| c.id == chosen) { chosen } else { HERE.into() };
        let online = |all: &[Computer]| all.iter().find(|c| c.id == id).map(|c| c.online);
        // Asking another computer takes a while, so only when that can have a new answer.
        let new = id == HERE || online(&computers) != online(&self.computers);
        if computers != self.computers {
            let row = |c: &Computer| Choice {
                id: c.id.clone(),
                name: c.name.clone().into(),
                note: (!c.online)
                    .then(|| if self.shared.backend.link(&c.id).apart() { "Not connected" } else { "Offline" }.into()),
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
        // Others can have begun or ended their work in this project.
        cx.notify();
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
        self.stage == Stage::Writing
            && written
            && (self.forks() || self.folder(cx).is_some() && !self.asks_git(cx))
            && self.obstacle(cx).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind_desktop::layout::LastTask;
    use std::rc::Rc;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn a_wish_stays_when_its_start_fails_and_takes_new_words(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-wish-{}", std::process::id()));
        let shared = Shared {
            last: Rc::new(LastTask { agent: Agent::Copilot.name().into(), ..LastTask::default() }.into()),
            ..Shared::made_up(data.clone(), cx)
        };
        cx.update(gpui_kit::init);
        shared.drafts().write(DRAFT, "Fix the cart".into());
        let (id, now) = shared.backend.add_wish("session:a", "Dark icons").unwrap();
        shared.wishes.update(cx, |list, cx| list.take(now, cx));
        let kept = shared.clone();
        let (task, cx) = cx.add_window_view(|window, cx| NewTask::new(shared, window, cx));
        let on_list = |cx: &mut VisualTestContext| {
            kept.wishes.read_with(cx, |list, _| list.get(&id).map(|wish| (wish.session.clone(), wish.text.clone())))
        };
        task.update_in(cx, |task, window, cx| {
            task.begin_in("shop".into(), None, Some(id.clone()), window, cx);
            assert_eq!(task.words(cx), "Dark icons");
            task.text.update(cx, |text, cx| text.set_value("Dark icons for all", window, cx));
            // A device that nobody knows, so no agent can start.
            task.computers = vec![Computer {
                id: "gone".into(),
                name: "Gone".into(),
                online: true,
                synced_at: String::new(),
                mine: true,
            }];
            task.reading = Task::ready(());
            task.folders = Some(Ok(vec![Folder { project: "shop".into(), path: "/none/shop".into() }]));
            for (menu, id) in [(&task.computer, "gone"), (&task.project, "/none/shop")] {
                menu.update(cx, |menu, cx| menu.choose(id, cx));
            }
            assert!(task.ready(cx));
            task.start(window, cx);
            assert!(task.starts() && kept.wishes.read(cx).starts.as_ref() == Some(&id));
        });
        cx.run_until_parked();
        task.update_in(cx, |task, window, cx| {
            assert!(!task.starts() && matches!(task.told(), Some(Err(_))));
            assert!(kept.wishes.read(cx).starts.is_none());
            assert_eq!(task.words(cx), "Dark icons for all");
            task.go_on_from(None, window, cx);
            assert_eq!(task.words(cx), "Fix the cart", "the draft waited");
        });
        let was = Some(("a".to_string(), "Dark icons for all".to_string()));
        assert_eq!(on_list(cx), was, "it is still on the list, with the new words");
        // New words are saved a moment after the last letter, and one that is gone leaves the page.
        task.update_in(cx, |task, window, cx| {
            task.begin_in("shop".into(), None, Some(id.clone()), window, cx);
            task.text.update(cx, |text, cx| text.set_value("Light icons", window, cx));
            task.save_wish_soon(window, cx);
        });
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(on_list(cx).unwrap().1, "Light icons");
        let gone = kept.backend.drop_wish(&id).unwrap();
        kept.wishes.update(cx, |list, cx| list.take(gone, cx));
        cx.run_until_parked();
        task.read_with(cx, |task, cx| assert_eq!(task.words(cx), "Fix the cart"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[gpui_kit::test]
    fn a_task_in_a_new_worktree_waits_until_git_has_answered(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-worktree-{}", std::process::id()));
        let shared = Shared {
            // The page asks this agent for its models, for which VS Code would have to run.
            last: Rc::new(LastTask { agent: Agent::Copilot.name().into(), ..LastTask::default() }.into()),
            ..Shared::made_up(data.clone(), cx)
        };
        cx.update(gpui_kit::init);
        let shop = "/none/shop";
        let (task, cx) = cx.add_window_view(|window, cx| {
            let mut task = NewTask::new(shared, window, cx);
            task.folders = Some(Ok(vec![Folder { project: "shop".into(), path: shop.into() }]));
            for (menu, id) in [(&task.computer, HERE), (&task.project, shop), (&task.place, WORKTREE)] {
                menu.update(cx, |menu, cx| menu.choose(id, cx));
            }
            task.text.update(cx, |text, cx| text.set_value("Fix the cart", window, cx));
            task
        });
        let mut ready = |names: Option<Vec<String>>| {
            task.update(cx, |task, cx| {
                let read = Instant::now();
                task.branches = names.map(|names| Branches { folder: shop.into(), read, names });
                task.ready(cx)
            })
        };
        let main = vec!["refs/heads/main".to_string()];
        assert_eq!([ready(None), ready(Some(Vec::new())), ready(Some(main))], [false, true, true]);
        // Git fails here, because the folder is not there.
        task.update(cx, |task, cx| {
            task.branches.as_mut().unwrap().read -= SAME;
            task.read_branches(cx);
        });
        cx.run_until_parked();
        assert!(task.read_with(cx, |task, _| task.has_branches()), "what git said before still counts");
        let _ = std::fs::remove_dir_all(data);
    }
}
