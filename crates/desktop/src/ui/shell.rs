//! The window's frame: the sidebar, and the page beside it.

use super::board::Board;
use super::new_task::{Ended, NewTask as TaskPage};
use super::parts::{self, Toast, Tone};
use super::results::{self, Results};
use super::session_menu::{Asked, What};
use super::session_view::SessionView;
use super::settings::{Page, Settings};
use super::sidebar::{Go, Sidebar};
use super::menu::{self, ShowBoard};
use super::{Back, NewTask, NextQuestion, NextSession, OpenSession, OpenSettings, PreviousQuestion, PreviousSession, Search, Shared, ToggleChanges, ToggleSidebar, folded, header, in_bar, now, still, toggle_at};
use crate::theme;
use agentmind_desktop::app::{AgentState, Overview, Reply, shown_path};
use agentmind_desktop::board::Column;
use agentmind_desktop::graph::Session;
use agentmind_desktop::kept::project_pin;
use agentmind_desktop::import::Import;
use agentmind_desktop::layout::{Look, Place};
use agentmind_desktop::settings::look;
use agentmind_desktop::task::{STARTS, Source};
use agentmind_desktop::words;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

/// The toast about a new task. There is one at a time.
const TASK: &str = "task";

/// "2 min" on a card must not stay "2 min".
const CLOCK: Duration = Duration::from_secs(30);

/// How often new sessions appear while the first reading runs.
const FILLS: Duration = Duration::from_secs(1);

/// How long the window stays where it is before its place is kept.
const RESTS: Duration = Duration::from_millis(500);

pub struct Shell {
    shared: Shared,
    /// None until the graph has been read for the first time.
    overview: Option<Result<Overview, String>>,
    /// How far the first reading of this computer is, until it is done.
    import: Option<Import>,
    /// Why the last reading failed, while the one before it stays on screen.
    stale: Option<String>,
    /// Every session, by the name that the person gave it.
    sessions: Vec<Arc<Session>>,
    /// Those that are not archived.
    listed: Vec<Arc<Session>>,
    /// The project whose board is shown; none for all of them.
    project: Option<String>,
    sidebar: Entity<Sidebar>,
    /// The sidebar lies over the page, because the window is too narrow for both.
    over: bool,
    /// The focus of the button that shows and hides the sidebar.
    toggle: FocusHandle,
    board: Entity<Board>,
    results: Entity<Results>,
    /// The session that is open, in place of the board.
    session: Option<Entity<SessionView>>,
    /// In front of the board or the session, which stay as they are.
    settings: Option<Entity<Settings>>,
    search: Entity<InputState>,
    task: Entity<TaskPage>,
    /// The New task page is shown, over the board or the session it was opened from.
    writing: bool,
    changed: async_channel::Sender<()>,
    /// The version of a waiting update that the person was told about.
    told: Option<String>,
    /// Ends with the window, so it takes no message from the next one.
    _reading: Task<()>,
    placing: Task<()>,
    /// The person asked to read it again.
    trying: bool,
    _watch: Vec<Subscription>,
}

impl Shell {
    /// `changes` says when what the window shows is out of date, and `changed` says so to it.
    pub fn new(
        shared: Shared,
        (changed, changes): (async_channel::Sender<()>, async_channel::Receiver<()>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let layout = shared.layout.get();
        let reading = cx.spawn_in(window, async move |this, cx| {
            let mut first = true;
            loop {
                let Ok(backend) = this.read_with(cx, |this, _| this.shared.backend.clone()) else { return };
                // Asked before the sessions, which would else miss what was read between the two.
                let read = cx.background_spawn(async move { (first.then(|| backend.import().ok()).flatten().filter(|import| import.reading), backend.overview()) });
                let (import, overview) = read.await;
                first = import.is_some();
                let shown = this.update_in(cx, |this, window, cx| {
                    this.import = import;
                    this.show(overview, window, cx);
                });
                if shown.is_err() {
                    return;
                }
                if first {
                    // The engine tells of the sessions only when it has read them all.
                    cx.background_executor().timer(FILLS).await;
                } else {
                    let _ = changes.recv().await;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CLOCK).await;
                if this.update(cx, |this, _| this.refresh()).is_err() {
                    return;
                }
            }
        })
        .detach();

        let board = cx.new(|cx| Board::new(shared.clone(), cx));
        let results = cx.new(|_| Results::new(shared.clone()));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search sessions, messages, commits and files…"));
        let sidebar = cx.new(|cx| Sidebar::new(shared.clone(), cx));
        let task = cx.new(|cx| TaskPage::new(shared.clone(), window, cx));
        let watch = vec![
            cx.subscribe_in(&task, window, |this, _, _: &Ended, window, cx| this.ended(window, cx)),
            cx.subscribe_in(&board, window, |this, _, open: &OpenSession, window, cx| this.open(open.clone(), window, cx)),
            cx.subscribe_in(&results, window, |this, _, open: &OpenSession, window, cx| {
                // First, because closing gives the focus back to where it was.
                window.close_dialog(cx);
                this.open(open.clone(), window, cx);
            }),
            cx.subscribe_in(&results, window, |this, _, go: &Go, window, cx| {
                window.close_dialog(cx);
                this.go(go.clone(), window, cx);
            }),
            cx.subscribe_in(&board, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx)),
            cx.subscribe_in(&sidebar, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx)),
            cx.subscribe_in(&sidebar, window, |this, _, go: &Go, window, cx| this.go(go.clone(), window, cx)),
            cx.subscribe_in(&search, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.find(cx),
                InputEvent::PressEnter { .. } => this.results.update(cx, |r, cx| r.open(None, window, cx)),
                _ => {}
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                // Once it rests, because it says so for every step while it is dragged.
                this.placing = cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(RESTS).await;
                    let _ = this.update_in(cx, |this, window, cx| this.keep_place(window, cx));
                });
                this.over &= window.viewport_size().width < theme::ROOMY;
                this.leave_sidebar(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                let page = this.on_screen(cx);
                if window.is_window_active() {
                    this.look_for_starters(cx);
                    this.shared.updates.update(cx, |updates, cx| updates.notice(cx));
                }
                if window.is_window_active() && this.shared.kept().back(page.as_deref()) {
                    this.shared.save_kept(cx);
                    this.sidebar.update(cx, |_, cx| cx.notify());
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                let look = this.shared.layout.get().look;
                if look == Look::System {
                    theme::show(look, Some(window), cx);
                }
                // On Linux this also comes when the desktop begins or stops to draw the title bar. The sidebar is drawn from its last picture until then.
                window.refresh();
            }),
            cx.observe_button_layout_changed(window, |_, window, _| window.refresh()),
            cx.observe_in(&shared.updates, window, |this, updates, window, cx| {
                let waiting = updates.read(cx).waiting().map(str::to_string);
                let told = std::mem::replace(&mut this.told, waiting.clone());
                // General says it already.
                let there = this.settings.as_ref().is_some_and(|settings| settings.read(cx).page == Page::General);
                if let Some(version) = waiting.filter(|version| !there && told.as_ref() != Some(version)) {
                    let shell = cx.weak_entity();
                    let show = move |window: &mut Window, cx: &mut App| {
                        let _ = shell.update(cx, |this, cx| this.go(Go::Settings(Page::General), window, cx));
                    };
                    Toast::new("update", Tone::You, format!("AgentMind {version} is ready")).about("It starts when AgentMind starts again.").act("Show", show).show(window, cx);
                }
                cx.notify();
            }),
        ];
        // A Mac and Windows know the look by now; on Linux this and the call above are what reads it.
        theme::show(layout.look, Some(window), cx);
        board.focus_handle(cx).focus(window, cx);
        let (backend, name) = (shared.backend.clone(), shared.name.clone());
        cx.spawn(async move |this, cx| {
            // Without it, the sidebar says "This Mac", and Settings tells why.
            if let Ok(read) = cx.background_spawn(async move { backend.name() }).await {
                name.replace(Some(read));
                let _ = this.update(cx, |this, cx| this.sidebar.update(cx, |_, cx| cx.notify()));
            }
        })
        .detach();
        let this = Self { shared, overview: None, import: None, sessions: Vec::new(), listed: Vec::new(), stale: None, task, writing: false, project: None, sidebar, over: false, toggle: cx.focus_handle(), board, results, session: None, settings: None, search, changed, told: None, _reading: reading, placing: Task::ready(()), trying: false, _watch: watch };
        this.look_for_starters(cx);
        this
    }

    /// Asks which agents a task can start with. One that was found is not asked again.
    fn look_for_starters(&self, cx: &mut Context<Self>) {
        for agent in STARTS.into_iter().filter(|agent| !self.shared.starters.borrow().contains(agent)) {
            let (backend, starters) = (self.shared.backend.clone(), self.shared.starters.clone());
            cx.spawn(async move |this, cx| {
                let state = cx.background_spawn(async move { backend.agent(agent) }).await;
                if state == AgentState::NotFound || starters.borrow().contains(&agent) {
                    return;
                }
                starters.borrow_mut().push(agent);
                let _ = this.update(cx, |this, cx| this.board.update(cx, |_, cx| cx.notify()));
            })
            .detach();
        }
    }

    /// The window opens there again.
    fn keep_place(&self, window: &Window, cx: &App) {
        let now = window.inner_window_bounds();
        let Bounds { origin, size } = now.get_bounds();
        let screen = window.display(cx).and_then(|screen| screen.uuid().ok()).map(|id| id.into_bytes());
        let maximized = matches!(now, WindowBounds::Maximized(_));
        let place = Place { screen, x: origin.x.into(), y: origin.y.into(), width: size.width.into(), height: size.height.into(), maximized };
        self.shared.keep_layout(|layout| layout.window = Some(place), cx);
    }

    fn refresh(&self) {
        let _ = self.changed.try_send(());
    }

    fn try_again(&self, id: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        parts::starts(parts::normal(id, "Try again"), assets::IconName::RefreshCw, self.trying).on_click(cx.listener(|this, _, _, cx| {
            this.trying = true;
            this.refresh();
            cx.notify();
        }))
    }

    fn show(&mut self, overview: Result<Overview, String>, window: &mut Window, cx: &mut Context<Self>) {
        self.trying = false;
        // What was read before is worth more than an error in its place.
        self.stale = overview.as_ref().err().filter(|_| matches!(self.overview, Some(Ok(_)))).cloned();
        if self.stale.is_some() {
            return cx.notify();
        }
        if let Ok(overview) = &overview {
            self.shared.busy.borrow_mut().see(&overview.sessions, now());
        }
        if let (Some(Ok(before)), Ok(now)) = (&self.overview, &overview)
            && self.shared.kept().notice(&before.sessions, &now.sessions, self.on_screen(cx).as_deref(), window.is_window_active())
        {
            self.shared.save_kept(cx);
        }
        let first = self.overview.is_none();
        self.overview = Some(overview);
        self.sort(false, window, cx);
        if first {
            // The menu can open the window with the search in it, before there is anything to find.
            self.find(cx);
        }
        if self.writing {
            self.task.update(cx, |task, cx| task.refresh(window, cx));
        }
        self.arrive(window, cx);
        cx.notify();
    }

    /// The session on the page.
    fn on_screen(&self, cx: &App) -> Option<String> {
        self.session.as_ref().filter(|_| !self.writing && self.settings.is_none()).map(|open| open.read(cx).session().id.clone())
    }

    /// Gives every session its own name, and the sidebar and the board all but the archived ones. `now` says that the person
    /// just asked for a change, so the rows move although the pointer is over them.
    fn sort(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(overview)) = &self.overview else { return };
        let woken = self.shared.kept().wake(&overview.sessions);
        if now || woken {
            self.shared.save_kept(cx);
        }
        self.sessions = self.shared.kept().named(&overview.sessions);
        // The page can still show a session that left the lists with its computer.
        let all = [&self.sessions[..], &self.shared.kept().named(&overview.apart)].concat();
        self.shared.sessions.replace(self.sessions.clone());
        self.listed = self.shared.kept().listed(&self.sessions);
        let listed = self.listed.clone();
        self.sidebar.update(cx, |sidebar, cx| sidebar.show(listed, now, cx));
        self.arrange(cx);
        if let Some(session) = &self.session {
            session.update(cx, |session, cx| session.update(&all, window, cx));
        }
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.show(self.sessions.clone(), cx));
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let (sessions, project) = (self.listed.clone(), self.project.clone());
        let today = self.overview.iter().flatten().map(|o| o.today.clone()).next().unwrap_or_default();
        self.board.update(cx, |board, cx| board.show(sessions, project, today, cx));
    }

    fn asked(&mut self, Asked { id, what, at }: &Asked, window: &mut Window, cx: &mut Context<Self>) {
        if id.starts_with(&project_pin("")) {
            self.shared.kept().pin(id);
            return self.sort(true, window, cx);
        }
        let Some(Ok(overview)) = &self.overview else { return };
        let Some(session) = overview.sessions.iter().chain(&overview.apart).find(|s| s.id == *id).cloned() else { return };
        match what {
            What::Rename => return self.rename(session, window, cx),
            What::BringBack => return self.bring_back(session, window, cx),
            What::Remove => return self.remove_worktree(session, window, cx),
            What::Fork => {
                let Some(named) = self.sessions.iter().find(|s| s.id == *id).cloned() else { return };
                self.task.update(cx, |task, _| task.go_on_from(Some(Source { session: named, at: at.clone() })));
                return self.new_task(window, cx);
            }
            What::HandOver => {
                let named = self.sessions.iter().find(|s| s.id == *id).cloned();
                let Some((named, agent)) = named.and_then(|named| Some((named.clone(), self.shared.next_agent(&named)?))) else { return };
                self.task.update(cx, |task, cx| task.hand_over(named, agent, window, cx));
                return self.new_task(window, cx);
            }
            What::Mark => self.shared.kept().mark(&session),
            What::Pin => self.shared.kept().pin(id),
            What::Archive => self.shared.kept().archive(&session, now()),
        }
        self.sort(true, window, cx);
        let gone = self.shared.kept().archived.contains_key(id);
        if *what == What::Archive {
            self.archived(id, gone, window, cx);
        }
        if gone && self.session.as_ref().is_some_and(|open| open.read(cx).session().id == *id) {
            if self.writing {
                self.session = None;
            } else {
                self.show_board(self.project.clone(), window, cx);
            }
        }
        cx.notify();
    }

    /// It is out of sight at once, so a toast says where it went and brings it back.
    fn archived(&self, id: &str, gone: bool, window: &mut Window, cx: &mut Context<Self>) {
        let key = SharedString::from(format!("archived {id}"));
        if !gone {
            return Toast::close(&key, window, cx);
        }
        let title = self.sessions.iter().find(|s| s.id == id).map_or(String::new(), |s| s.title.clone());
        let (this, asked) = (cx.weak_entity(), Asked { id: id.into(), what: What::Archive, at: None });
        let undo = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                // It comes back by itself when its agent works again.
                let still = this.shared.kept().archived.contains_key(&asked.id);
                if still {
                    this.asked(&asked, window, cx);
                }
            });
        };
        Toast::new(key, Tone::Good, "Archived").about(title).act("Undo", undo).show(window, cx);
    }

    /// `session` has the title that its agent gave it.
    fn rename(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.sessions.iter().find(|s| s.id == session.id).map_or(String::new(), |s| s.title.clone());
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(session.title.clone()).default_value(now));
        let (this, first) = (cx.weak_entity(), Cell::new(true));
        window.open_alert_dialog(cx, move |alert, window, cx| {
            if first.replace(false) {
                name.update(cx, |name, cx| {
                    name.focus(window, cx);
                    name.select_all(window, cx);
                });
            }
            let (this, session, written) = (this.clone(), session.clone(), name.clone());
            let alert = parts::asking(alert, "Rename session", "Only on this device. Without a name, it has the title from its agent.", "Rename", cx);
            alert.child(Input::new(&name).aria_label("Name")).on_ok(move |_, window, cx| {
                let name = written.read(cx).value();
                let _ = this.update(cx, |this, cx| {
                    this.shared.kept().rename(&session, &name);
                    this.sort(true, window, cx);
                    cx.notify();
                });
                true
            })
        });
    }

    fn bring_back(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = session.worktree.as_ref().and_then(|tree| tree.main.as_ref()) else { return };
        let (backend, name) = (self.shared.backend.clone(), shown_path(&main.to_string_lossy()));
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (backend, session, name) = (backend.clone(), session.clone(), name.clone());
            let what = format!("All work of this worktree goes into {name}, where you can look at it and commit it. If you changed the same places there, nothing happens.");
            parts::asking(alert, "Bring work back?", what, "Bring back", cx).on_ok(move |_, window, cx| {
                let (backend, id, name) = (backend.clone(), session.id.clone(), name.clone());
                let work = move || backend.bring_back(&id).map(|files| format!("{} changed in {name}.", words::count(files, "file")));
                report(work, ["Bringing work back", "Work brought back", "The work was not brought back"], window, cx);
                true
            })
        });
    }

    /// First looks at what would be lost, and removes only that.
    fn remove_worktree(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), session.id.clone());
        let looking = cx.background_spawn(async move { backend.left(&id) });
        cx.spawn_in(window, async move |this, cx| {
            let left = looking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let left = match left {
                    Ok(left) => left,
                    Err(why) => return Toast::new(WORKTREE, Tone::Bad, "The worktree was not removed").about(why).show(window, cx),
                };
                let backend = this.shared.backend.clone();
                window.open_alert_dialog(cx, move |alert, _, cx| {
                    let (backend, id, left) = (backend.clone(), session.id.clone(), left.clone());
                    parts::asking_to_lose(alert, "Remove worktree?", words::removing(&left), "Remove", cx).on_ok(move |_, window, cx| {
                        let (backend, id, left) = (backend.clone(), id.clone(), left.clone());
                        let work = move || backend.remove_worktree(&id, &left).map(|_| "Its session is still here.".into());
                        report(work, ["Removing the worktree", "Worktree removed", "The worktree was not removed"], window, cx);
                        true
                    })
                });
            });
        })
        .detach();
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_string();
        self.results.update(cx, |results, cx| results.search(query, &self.sessions, cx));
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.search.update(cx, |search, cx| search.set_value("", window, cx));
        self.find(cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.put_away(cx));
        let (search, results, first) = (self.search.clone(), self.results.clone(), Cell::new(true));
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                search.focus_handle(cx).focus(window, cx);
            }
            let moved = results.clone();
            let dialog = dialog.w(theme::PALETTE).margin_top(theme::PALETTE_TOP).close_button(false).entrance(DialogEntrance::None);
            dialog.p_0().rounded(theme::TRAY_RADIUS).bg(cx.theme().muted).child(
                results::palette(&search, &results, window, cx)
                    .id("search")
                    .role(Role::Group)
                    .aria_label("Search")
                    // The arrow keys move through what was found while the cursor stays in the field.
                    .capture_key_down(move |event: &KeyDownEvent, _, cx| {
                        let step = match event.keystroke.key.as_str() {
                            "up" => -1,
                            "down" => 1,
                            _ => return,
                        };
                        moved.update(cx, |results, cx| results.move_by(step, cx));
                        cx.stop_propagation();
                    }),
            )
        });
    }

    pub(super) fn go(&mut self, go: Go, window: &mut Window, cx: &mut Context<Self>) {
        self.over = false;
        self.leave_sidebar(window, cx);
        match go {
            Go::NewTask => {
                self.task.update(cx, |task, _| task.go_on_from(None));
                self.new_task(window, cx)
            }
            Go::Task => self.new_task(window, cx),
            Go::Search => self.search(window, cx),
            Go::Board => self.show_board(None, window, cx),
            Go::Project(name) => self.show_board(Some(name), window, cx),
            Go::Session(id) => self.open(OpenSession { id, hit: None }, window, cx),
            Go::Settings(page) => self.open_settings(page, window, cx),
            Go::Back => self.back(window, cx),
            // The sidebar opens them itself.
            Go::More | Go::Rest(_) => {}
        }
    }

    fn show_board(&mut self, project: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let page = project.clone().map_or(Go::Board, Go::Project);
        self.close_settings();
        (self.session, self.project, self.writing) = (None, project, false);
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(page, cx));
        self.arrange(cx);
        self.board.focus_handle(cx).focus(window, cx);
        self.watch(window, cx);
        cx.notify();
    }

    fn open(&mut self, open: OpenSession, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.iter().find(|s| s.id == open.id).cloned() else { return };
        let view = match &self.session {
            Some(view) => view.clone(),
            None => {
                let view = cx.new(|cx| SessionView::new(self.shared.clone(), session.clone(), window, cx));
                cx.subscribe_in(&view, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx)).detach();
                cx.subscribe_in(&view, window, |this, _, open: &OpenSession, window, cx| this.open(open.clone(), window, cx)).detach();
                view
            }
        };
        view.update(cx, |view, cx| view.open(session, open.hit, window, cx));
        self.seen(&open.id, cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(Go::Session(open.id), cx));
        self.close_settings();
        (self.session, self.writing) = (Some(view), false);
        self.watch(window, cx);
        cx.notify();
    }

    /// Settings and a new task cover the open session, and then nobody sees what its agent does. How a new task starts is
    /// seen on its own page, and from every other one in a toast.
    fn watch(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing && self.settings.is_none() {
            Toast::close(&TASK.into(), window, cx);
        } else if self.task.read(cx).starts() {
            self.tell(Tone::Busy, "Starting the task", "", ("Show", Go::Task), window, cx);
        }
        let seen = !self.writing && self.settings.is_none();
        self.session.iter().for_each(|view| view.update(cx, |view, cx| view.watch(seen, cx)));
    }

    /// A session that comes on screen is read.
    fn seen(&self, id: &str, cx: &App) {
        if self.shared.kept().unread.remove(id) {
            self.shared.save_kept(cx);
        }
    }

    fn open_settings(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        match &self.settings {
            Some(settings) => settings.update(cx, |settings, cx| settings.turn_to(page, window, cx)),
            None => {
                let settings = cx.new(|cx| Settings::new(self.shared.clone(), self.sessions.clone(), page, window, cx));
                cx.subscribe_in(&settings, window, |this, _, go: &Go, window, cx| this.go(go.clone(), window, cx)).detach();
                cx.subscribe_in(&settings, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx)).detach();
                self.settings = Some(settings);
                self.shared.listed.set(Some(true));
                self.over = false;
            }
        }
        self.watch(window, cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(Go::Settings(page), cx));
        match &self.settings {
            Some(settings) if folded(&self.shared, window) => settings.focus_handle(cx).focus(window, cx),
            _ => self.sidebar.focus_handle(cx).focus(window, cx),
        }
        cx.notify();
    }

    /// From Settings and from a new task to where they were opened, from a session to its board, and from one project's
    /// board to all of them.
    /// Whether they were open.
    fn close_settings(&mut self) -> bool {
        self.shared.listed.set(None);
        self.settings.take().is_some()
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.over {
            return self.fold(window, cx);
        }
        let settings = self.close_settings();
        if settings && self.writing {
            return self.new_task(window, cx);
        }
        if std::mem::take(&mut self.writing) || settings {
            let Some(view) = self.session.clone() else { return self.show_board(self.project.clone(), window, cx) };
            let id = view.read(cx).session().id.clone();
            self.seen(&id, cx);
            let page = Go::Session(id);
            self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(page, cx));
            view.update(cx, |view, cx| view.focus(window, cx));
            self.watch(window, cx);
            return cx.notify();
        }
        let project = self.project.clone().filter(|_| self.session.is_some());
        self.show_board(project, window, cx);
    }

    fn new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.close_settings();
        self.writing = true;
        self.watch(window, cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(Go::NewTask, cx));
        self.task.update(cx, |task, cx| {
            task.refresh(window, cx);
            task.focus(window, cx);
        });
        cx.notify();
    }

    /// Opens the session of a task that just started, once it has been read. Someone who went on to another page stays there.
    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let started = self.task.read(cx).session().and_then(|id| self.sessions.iter().find(|s| s.id == id));
        let Some((id, title)) = started.map(|s| (s.id.clone(), s.title.clone())) else { return };
        let next = self.task.update(cx, |task, cx| {
            let next = task.next().is_some();
            task.finish(None, window, cx);
            next
        });
        if self.writing && self.settings.is_none() {
            if !next {
                return self.open(OpenSession { id, hit: None }, window, cx);
            }
            // The person chose what comes next meanwhile, and stays to write it.
            self.task.update(cx, |task, cx| task.focus(window, cx));
        }
        self.tell(Tone::Good, "Task started", title, ("Open", Go::Session(id)), window, cx);
    }

    fn ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.arrive(window, cx);
        let (tone, title, about) = match self.task.read(cx).told().cloned() {
            None => return,
            Some(_) if self.writing && self.settings.is_none() => return self.task.update(cx, |task, cx| task.focus(window, cx)),
            Some(Ok(good)) => (Tone::Good, "Task started", good),
            Some(Err(why)) => (Tone::Bad, "The task did not start", why),
        };
        self.tell(tone, title, about, ("Show", Go::Task), window, cx);
    }

    fn tell(&self, tone: Tone, title: &'static str, about: impl Into<SharedString>, (verb, go): (&'static str, Go), window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let act = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.go(go.clone(), window, cx));
        };
        Toast::new(TASK, tone, title).about(about).act(verb, act).show(window, cx);
    }

    fn step(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.sidebar.read(cx).beside(step) {
            self.open(OpenSession { id, hit: None }, window, cx);
        }
    }

    fn step_question(&mut self, step: isize, window: &Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.as_ref().filter(|_| !self.writing && self.settings.is_none()) {
            session.update(cx, |session, cx| session.step_question(step, window, cx));
        }
    }

    fn fold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What the person chose is about the sidebar beside the page, not about a narrow window or Settings.
        if let Some(listed) = self.shared.listed.get() {
            self.shared.listed.set(Some(!listed));
        } else if window.viewport_size().width < theme::ROOMY {
            self.over ^= true;
            if self.over {
                self.sidebar.focus_handle(cx).focus(window, cx);
            }
        } else {
            self.shared.keep_layout(|layout| layout.sidebar_open ^= true, cx);
        }
        self.leave_sidebar(window, cx);
        cx.notify();
    }

    /// What the menu says and offers now.
    fn menu(&self, window: &Window, cx: &App) -> menu::Now {
        let session = self.session.as_ref().filter(|_| !self.writing && self.settings.is_none());
        let sidebar = self.sidebar.read(cx);
        menu::Now {
            window: true,
            full: window.is_fullscreen(),
            sidebar: self.over || !folded(&self.shared, window),
            changes: session.map(|session| session.read(cx).changes_seen(window)),
            back: self.over || self.settings.is_some() || self.writing || self.session.is_some() || self.project.is_some(),
            previous: sidebar.beside(-1).is_some(),
            next: sidebar.beside(1).is_some(),
            update: self.shared.updates.read(cx).waiting().is_some(),
        }
    }

    /// How many sessions need the person that the page on screen does not show.
    fn waiting_elsewhere(&self, cx: &App) -> usize {
        let here = |s: &Session| match (&self.session, &self.project) {
            (Some(open), _) => open.read(cx).session().id == s.id,
            (None, Some(project)) => *project == s.project,
            (None, None) => true,
        };
        self.listed.iter().filter(|s| Column::of(s) == Column::NeedsYou && !here(s)).count()
    }

    /// The keyboard would be lost with the sidebar, so its button takes over.
    fn leave_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.over || !folded(&self.shared, window) {
            return;
        }
        self.sidebar.update(cx, |sidebar, cx| sidebar.hidden(cx));
        if self.sidebar.focus_handle(cx).contains_focused(window, cx) {
            self.toggle.focus(window, cx);
        }
    }

    /// The board's name and how many sessions are open.
    fn title(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let of = |project: &Option<String>| project.as_deref().map_or("Board", words::project).to_string();
        let open = self.overview.as_ref().and_then(|o| o.as_ref().ok()).map(|_| {
            let mine = self.listed.iter().filter(|s| self.project.as_ref().is_none_or(|p| *p == s.project));
            mine.filter(|s| Column::of(s) != Column::Finished).count()
        });
        let quiet = cx.theme().muted_foreground;
        let content = h_flex()
            .min_w_0()
            .gap(px(10.))
            .child(div().min_w_0().truncate().text_size(theme::READING).font_weight(FontWeight::MEDIUM).child(of(&self.project)))
            .children(open.map(|n| div().flex_none().text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers()).child(format!("{n} open"))))
            .children(self.project.is_some().then(|| {
                in_bar(parts::icon("all-projects", IconName::Close, "Show all projects").on_click(cx.listener(|this, _, window, cx| this.show_board(None, window, cx))))
            }));
        header(content, &self.shared, window, cx).into_any_element()
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let message = |title: &str, text: String| {
            let header = EmptyHeader::new()
                .title(EmptyTitle::new().child(title.to_string()))
                .description(EmptyDescription::new().font_features(theme::numbers()).child(text));
            Empty::new().h_full().header(header)
        };
        match &self.overview {
            None => super::board::loading(&self.shared, window, cx),
            Some(Err(e)) => {
                message("AgentMind cannot read its data", e.clone()).content(EmptyContent::new().child(self.try_again("retry", cx))).into_any_element()
            }
            Some(Ok(overview)) if overview.sessions.is_empty() => match &self.import {
                Some(import) => {
                    let far = import.progress.filter(|(_, all)| *all > 0).and_then(|_| look(import, false)).unwrap_or_default();
                    div().id("reading").role(Role::Status).size_full().child(message("Reading your sessions", far)).into_any_element()
                }
                None => {
                    let start = parts::main("first-task", "New task").on_click(cx.listener(|this, _, window, cx| this.go(Go::NewTask, window, cx)));
                    message("No sessions yet", "Start an agent in a project.".into()).content(EmptyContent::new().child(start)).into_any_element()
                }
            },
            Some(Ok(_)) => self.board.clone().into_any_element(),
        }
    }
}

/// The width that the kit gives a window button at the right.
pub const WINDOW_BUTTON: Pixels = px(34.);

/// The window's buttons at the left and at the right that are in the page itself on Linux, where people choose the side. Both are empty when the desktop draws them, and on other systems.
/// The toast about a worktree.
const WORKTREE: &str = "worktree";

/// Works away from the window's thread. One toast says that it runs, and then that it worked or failed.
fn report(work: impl FnOnce() -> Reply<String> + Send + 'static, [runs, good, bad]: [&'static str; 3], window: &mut Window, cx: &mut App) {
    Toast::new(WORKTREE, Tone::Busy, runs).show(window, cx);
    let working = cx.background_spawn(async move { work() });
    let told = async move |cx: &mut AsyncWindowContext| {
        let toast = match working.await {
            Ok(words) => Toast::new(WORKTREE, Tone::Good, good).about(words),
            Err(why) => Toast::new(WORKTREE, Tone::Bad, bad).about(why),
        };
        let _ = cx.update(|window, cx| toast.show(window, cx));
    };
    window.spawn(cx, told).detach();
}

pub fn window_buttons(window: &Window, cx: &App) -> [Vec<WindowButton>; 2] {
    let ours = cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. });
    cx.button_layout().filter(|_| ours).map(|layout| possible(layout, window.window_controls())).unwrap_or_default()
}

/// A desktop may be able to do less than its setting names.
fn possible(layout: WindowButtonLayout, can: WindowControls) -> [Vec<WindowButton>; 2] {
    let can = |button: &WindowButton| match button {
        WindowButton::Minimize => can.minimize,
        WindowButton::Maximize => can.maximize,
        WindowButton::Close => true,
    };
    [layout.left, layout.right].map(|side| side.into_iter().flatten().filter(can).collect())
}

/// Looks and works as the kit's own. The kit cannot draw one side alone.
pub fn window_button(button: WindowButton, window: &Window, cx: &App) -> impl IntoElement + use<> {
    let (name, icon) = match button {
        WindowButton::Minimize => ("Minimize", IconName::WindowMinimize),
        WindowButton::Maximize if window.is_maximized() => ("Restore", IconName::WindowRestore),
        WindowButton::Maximize => ("Maximize", IconName::WindowMaximize),
        WindowButton::Close => ("Close", IconName::WindowClose),
    };
    let theme = cx.theme();
    let (words, hovered, pressed) = match button {
        WindowButton::Close => (theme.danger_foreground, theme.danger, theme.danger_active),
        _ => (theme.secondary_foreground, theme.secondary_hover, theme.secondary_active),
    };
    div()
        .id(name)
        .role(Role::Button)
        .aria_label(name)
        .flex()
        .items_center()
        .justify_center()
        .w(WINDOW_BUTTON)
        .h(theme::HEADER)
        .hover(|d| d.bg(hovered).text_color(words))
        .active(|d| d.bg(pressed).text_color(words))
        // A press here does not move the window.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, _| match button {
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
            WindowButton::Close => window.remove_window(),
        })
        .child(Icon::new(icon).small())
        .test_support()
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.settings.is_some() || !self.writing && self.session.is_none() {
            parts::keep_clear(None, window, cx);
        }
        let now = self.menu(window, cx);
        let bar = self.sidebar.read(cx).menu.clone();
        cx.defer(move |cx| {
            if menu::show(now, cx)
                && let Some(bar) = bar
            {
                bar.update(cx, |bar, cx| bar.reload(cx));
            }
        });
        let page = match (&self.settings, &self.session) {
            (Some(settings), _) => settings.clone().into_any_element(),
            _ if self.writing => self.task.clone().into_any_element(),
            (None, Some(session)) => session.clone().into_any_element(),
            (None, None) => {
                let empty = !matches!(&self.overview, Some(Ok(overview)) if !overview.sessions.is_empty());
                // The shortcuts need a focus also while no board is drawn.
                let focus = self.board.focus_handle(cx);
                let body = div().flex_1().min_h_0().when(empty, |d| d.track_focus(&focus)).child(self.body(window, cx));
                v_flex().size_full().child(self.title(window, cx)).child(body).into_any_element()
            }
        };
        let stale = self.stale.as_ref().map(|why| {
            h_flex()
                .id("stale")
                .role(Role::Status)
                .flex_none()
                .px(theme::PAGE)
                .py(theme::CLOSE)
                .gap(theme::CLOSE)
                .text_size(theme::BODY)
                .border_t_1()
                .border_color(cx.theme().border)
                .child(Icon::new(IconName::CircleAlert).small().text_color(theme::danger(cx.theme())))
                .child(div().flex_1().min_w_0().truncate().child(format!("This is not up to date. {why}")))
                .child(self.try_again("again", cx))
        });
        let (beside, over) = (!folded(&self.shared, window), self.over);
        let sidebar = div().flex_none().w(theme::SIDEBAR).h_full().child(still(&self.sidebar, window));
        let words = if beside || over { "Hide the sidebar" } else { "Show the sidebar" };
        let waiting = if beside || over { 0 } else { self.waiting_elsewhere(cx) };
        let label = match waiting {
            0 => words.to_string(),
            1 => format!("{words}. 1 other session needs you"),
            n => format!("{words}. {n} other sessions need you"),
        };
        let dot = (waiting > 0).then(|| div().absolute().top(px(6.)).right(px(5.)).child(parts::sign(Tone::You, cx)));
        // First for the keyboard, although it is drawn last, over the top row of the sidebar or of the page.
        let toggle = parts::icon("sidebar-toggle", Icon::new(IconName::PanelLeft).text_color(theme::label(cx.theme())), words)
            .size(theme::TOGGLE)
            .track_focus(&self.toggle)
            .tab_index(-1)
            .accessibility_label(label)
            .aria_expanded(beside || over)
            .tooltip_with_action(words, &ToggleSidebar, Some("Shell"))
            .on_click(cx.listener(|this, _, window, cx| this.fold(window, cx)));
        let close = cx.listener(|this, _: &MouseDownEvent, window, cx| this.fold(window, cx));
        let [at_left, _] = window_buttons(window, cx);
        let at_left = at_left.into_iter().map(|button| window_button(button, window, cx)).collect::<Vec<_>>();
        div()
            .id("shell")
            .key_context("Shell")
            // An item of the menu is dimmed when nothing takes its action.
            .when(now.back, |d| d.on_action(cx.listener(|this, _: &Back, window, cx| this.back(window, cx))))
            .on_action(cx.listener(|this, _: &ShowBoard, window, cx| this.go(Go::Board, window, cx)))
            .on_action(cx.listener(|this, _: &Search, window, cx| this.search(window, cx)))
            .on_action(cx.listener(|this, _: &NewTask, window, cx| this.go(Go::NewTask, window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(Page::General, window, cx)))
            .when(now.previous, |d| d.on_action(cx.listener(|this, _: &PreviousSession, window, cx| this.step(-1, window, cx))))
            .when(now.next, |d| d.on_action(cx.listener(|this, _: &NextSession, window, cx| this.step(1, window, cx))))
            .on_action(cx.listener(|this, _: &PreviousQuestion, window, cx| this.step_question(-1, window, cx)))
            .on_action(cx.listener(|this, _: &NextQuestion, window, cx| this.step_question(1, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| this.fold(window, cx)))
            .when(now.changes.is_some(), |d| {
                d.on_action(cx.listener(|this, _: &ToggleChanges, window, cx| {
                    if let Some(session) = this.session.as_ref().filter(|_| !this.writing && this.settings.is_none()) {
                        session.update(cx, |session, cx| session.toggle_changes(window, cx));
                    }
                }))
            })
            .relative()
            .flex()
            .size_full()
            .bg(cx.theme().title_bar)
            .text_color(cx.theme().foreground)
            .map(|d| {
                let page = v_flex().flex_1().min_w_0().h_full().child(div().flex_1().min_h_0().child(page)).children(stale);
                match (beside, over) {
                    (true, _) => d.child(sidebar).child(page),
                    (false, true) => d
                        .child(page)
                        // Below the header, because the window's own buttons are there.
                        .child(div().absolute().inset_0().top(theme::HEADER).occlude().on_mouse_down(MouseButton::Left, close))
                        .child(sidebar.absolute().top_0().left_0().occlude().shadow_lg()),
                    (false, false) => d.child(page),
                }
            })
            .child(h_flex().absolute().top_0().left_0().occlude().children(at_left))
            .child(div().absolute().top((theme::HEADER - theme::TOGGLE) / 2.).left(toggle_at(window, cx)).occlude().child(toggle).children(dot))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::possible;
    use gpui_kit::{WindowButton, WindowButtonLayout, WindowControls};

    #[test]
    fn window_buttons_keep_their_side_and_only_those_that_work_are_shown() {
        let shown = |setting: &str, can| possible(WindowButtonLayout::parse(setting).unwrap(), can);
        let all = WindowControls::default();
        assert_eq!(shown("close,minimize:maximize", all), [vec![WindowButton::Close, WindowButton::Minimize], vec![WindowButton::Maximize]]);
        assert_eq!(shown("appmenu:close", all), [vec![], vec![WindowButton::Close]]);
        assert_eq!(shown("close,minimize,maximize:", WindowControls { minimize: false, maximize: false, ..all }), [vec![WindowButton::Close], vec![]]);
    }
}
