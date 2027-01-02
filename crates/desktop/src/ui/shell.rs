mod approvals;
mod asked;
mod drawn;
mod import;
mod pages;
mod share;
#[cfg(test)]
mod tests;
mod window_buttons;

use super::board::Board;
use super::files::ShowFile;
use super::menu::{self};
use super::needs_you::NeedsYou;
use super::new_task::{Ended, NewTask as TaskPage};
use super::parts::{self, Toast, Tone};
use super::results::{self, Results};
use super::session_menu::Asked;
use super::session_view::SessionView;
use super::settings::{Page, Settings};
use super::sidebar::{Go, Sidebar};
use super::status_bar::StatusBar;
use super::update_window::UpdateWindow;
use super::{OpenSession, Shared, folded, notify, now};
use crate::theme;
use agentmind_desktop::app::Overview;
use agentmind_desktop::board::Column;
use agentmind_desktop::files::Root;
use agentmind_desktop::graph::Session;
use agentmind_desktop::import::Import;
use agentmind_desktop::layout::{Look, Place, WhereLeft};
use agentmind_desktop::status::{self, Facts};
use agentmind_desktop::task::STARTS;
use agentmind_desktop::words;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::*;
use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};
pub use window_buttons::{WINDOW_BUTTON, window_button, window_buttons};

/// "2 min" on a card must not stay "2 min".
const CLOCK: Duration = Duration::from_secs(30);

/// One step of an agent is told more than once: when it was read, and when the graph changed. All are one reading.
const TOLD: Duration = Duration::from_millis(50);

const SEARCHES: &str = "Search sessions, messages, commits and files…";

/// How often new sessions appear while the first reading runs.
const FILLS: Duration = Duration::from_secs(1);
/// Between two looks at what was imported, after the first.
const IMPORT: Duration = Duration::from_secs(10);

/// After this time a dialog that has closed has given the keyboard back.
const GIVES_BACK: Duration = Duration::from_millis(300);

/// How long the window stays where it is before its place is kept.
const RESTS: Duration = Duration::from_millis(500);

pub struct Shell {
    shared: Shared,
    /// None until the graph has been read for the first time.
    overview: Option<Result<Overview, String>>,
    /// Its sessions as the engine said them, see `Drafts::show_turns`.
    said: Vec<Arc<Session>>,
    /// How far the first reading of this computer is, until it is done.
    import: Option<Import>,
    /// The question about the import came in this run.
    import_asked: bool,
    /// And was closed again.
    import_closed: bool,
    /// The agents that were new on this device in this run.
    told_new: Vec<agentmind_desktop::graph::Agent>,
    /// Why the last reading failed, while the one before it stays on screen.
    stale: Option<String>,
    /// Every session, by the name that the person gave it.
    sessions: Vec<Arc<Session>>,
    listed: Vec<Arc<Session>>,
    /// None for the board of all.
    project: Option<String>,
    sidebar: Entity<Sidebar>,
    status: Entity<StatusBar>,
    /// The sidebar lies over the page, because the window is too narrow for both.
    over: bool,
    toggle: FocusHandle,
    board: Entity<Board>,
    needs: Entity<NeedsYou>,
    /// The page Needs you is there instead of the board.
    asking: bool,
    results: Entity<Results>,
    pub session: Option<Entity<SessionView>>,
    /// With the one that is open. Each stays as the person left it.
    tabs: Vec<Entity<SessionView>>,
    /// Where the person left the window before, until the sessions have been read once.
    left: Option<WhereLeft>,
    /// What the engine was told last that the window has in hand, see `App::note_in_hand`. None before the first time.
    in_hand: Option<Vec<String>>,
    /// Tabs that came back and have not read their session yet.
    unopened: Vec<Entity<SessionView>>,
    /// Until "What is new" was considered once after the start, which it may do over any page.
    starting: bool,
    wanted: Option<OpenSession>,
    /// In front of the board or the session, which stay as they are.
    settings: Option<Entity<Settings>>,
    search: Entity<InputState>,
    task: Entity<TaskPage>,
    /// That page with its right panel.
    beside: Entity<SessionView>,
    /// The New task page is shown, over the board or the session it was opened from.
    writing: bool,
    changed: async_channel::Sender<()>,
    /// The version of a waiting update that the person was told about.
    told: Option<String>,
    update_window: WeakEntity<UpdateWindow>,
    /// The approvals for which the person was asked.
    asked_already: Vec<(String, i64)>,
    /// Ends with the window, so it takes no message from the next one.
    _reading: Task<()>,
    /// New devices whose person is to be asked what they get.
    to_ask: share::ToAsk,
    _devices: Task<()>,
    placing: Task<()>,
    /// The sidebar just got this width, which is kept once it rests.
    widening: Task<()>,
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
        super::badge::opened(window);
        let reading = Self::read_on(changes, window, cx);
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
        let needs = cx.new(|cx| NeedsYou::new(shared.clone(), cx));
        let results = cx.new(|_| Results::new(shared.clone()));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCHES));
        let sidebar = cx.new(|cx| Sidebar::new(shared.clone(), cx));
        let status = cx.new(|_| StatusBar::default());
        let task = cx.new(|cx| TaskPage::new(shared.clone(), window, cx));
        let beside = cx.new(|cx| SessionView::for_task(shared.clone(), task.clone(), window, cx));
        let mut watch = vec![
            cx.subscribe_in(&task, window, |this, _, _: &Ended, window, cx| this.ended(window, cx)),
            cx.subscribe_in(&board, window, |this, _, open: &OpenSession, window, cx| {
                this.open(open.clone(), window, cx)
            }),
            cx.subscribe_in(&needs, window, |this, _, open: &OpenSession, window, cx| {
                this.open(open.clone(), window, cx)
            }),
            cx.subscribe_in(&results, window, |this, _, open: &OpenSession, window, cx| {
                // First, because closing gives the focus back to where it was.
                window.close_dialog(cx);
                this.open(open.clone(), window, cx);
            }),
            cx.subscribe_in(&results, window, |this, _, file: &ShowFile, window, cx| {
                window.close_dialog(cx);
                this.in_page(cx, |page, cx| page.open_found(file, window, cx));
            }),
            cx.subscribe_in(&results, window, |this, _, go: &Go, window, cx| {
                window.close_dialog(cx);
                this.go(go.clone(), window, cx);
            }),
            cx.subscribe_in(&board, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx)),
            cx.subscribe_in(&sidebar, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx)),
            cx.subscribe_in(&sidebar, window, |this, _, go: &Go, window, cx| this.go(go.clone(), window, cx)),
            cx.subscribe_in(&status, window, |this, _, go: &Go, window, cx| this.go(go.clone(), window, cx)),
            cx.subscribe_in(&search, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.find(cx),
                InputEvent::PressEnter { .. } => this.results.update(cx, |r, cx| r.open(None, window, cx)),
                _ => {}
            }),
        ];
        watch.extend(Self::watch_window(&shared, window, cx));
        watch.push(cx.on_focus_lost(window, Self::regain));
        // A Mac and Windows know the look by now; on Linux this and the call above are what reads it.
        theme::show(layout.look, Some(window), cx);
        board.focus_handle(cx).focus(window, cx);
        let seen = shared.backend.seen().filter(|seen| !seen.sessions.is_empty());
        let left = Some(shared.left.borrow().clone());
        let mut this = Self {
            shared,
            overview: None,
            said: Vec::new(),
            import: None,
            import_asked: false,
            import_closed: false,
            told_new: Vec::new(),
            sessions: Vec::new(),
            listed: Vec::new(),
            stale: None,
            task,
            beside,
            writing: false,
            project: None,
            sidebar,
            status,
            over: false,
            toggle: cx.focus_handle(),
            board,
            needs,
            asking: false,
            results,
            session: None,
            tabs: Vec::new(),
            left,
            in_hand: None,
            unopened: Vec::new(),
            starting: true,
            wanted: None,
            settings: None,
            search,
            changed,
            told: None,
            update_window: WeakEntity::new_invalid(),
            asked_already: Vec::new(),
            _reading: reading,
            to_ask: share::ToAsk::default(),
            _devices: Self::look_at_devices(window, cx),
            placing: Task::ready(()),
            widening: Task::ready(()),
            trying: false,
            _watch: watch,
        };
        this.read_name(cx);
        this.look_for_starters(cx);
        // From before the window was closed, or read while it was made. So its first picture has the sessions already.
        if let Some(seen) = seen {
            this.show(Ok(seen), window, cx);
        }
        this
    }

    fn read_on(changes: async_channel::Receiver<()>, window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let (mut first, mut looked) = (true, None);
            loop {
                let known = this.read_with(cx, |this, _| (this.shared.backend.clone(), this.overview.is_some()));
                let Ok((backend, known)) = known else { return };
                // Asked before the sessions, which would else miss what was read between the two.
                // After the first look only now and then, because it counts the sessions of each agent.
                let again = looked.is_none_or(|at: Instant| at.elapsed() > IMPORT);
                let read = cx.background_spawn(async move {
                    let import = (first || again).then(|| backend.import().ok()).flatten();
                    (import, backend.importing(), if known { backend.overview() } else { backend.first() })
                });
                let (import, importing, overview) = read.await;
                if import.is_some() {
                    looked = Some(Instant::now());
                }
                first &= import.as_ref().is_some_and(|import| import.reading);
                let shown = this.update_in(cx, |this, window, cx| {
                    if import.is_some() {
                        this.import = import;
                    }
                    this.sidebar.update(cx, |sidebar, cx| sidebar.fills(importing.map(words::importing), cx));
                    this.show(overview, window, cx);
                    // Not in `show`, which also runs before the window can have a dialog.
                    this.ask_approvals(window, cx);
                    this.ask_import(window, cx);
                    if !this.import_waits(true) {
                        this.let_programs_start(cx);
                    }
                    this.show_news(window, cx);
                });
                if shown.is_err() {
                    return;
                }
                if first {
                    // The engine tells of the sessions only when it has read them all.
                    cx.background_executor().timer(FILLS).await;
                } else {
                    let _ = changes.recv().await;
                    cx.background_executor().timer(TOLD).await;
                    let _ = changes.try_recv();
                }
            }
        })
    }

    fn watch_window(shared: &Shared, window: &mut Window, cx: &mut Context<Self>) -> [Subscription; 5] {
        [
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
                if !window.is_window_active() {
                    this.sidebar.update(cx, |sidebar, cx| sidebar.let_go(cx));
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
                // On Linux also when the desktop begins or stops to draw the title bar. The sidebar is a kept picture.
                window.refresh();
            }),
            cx.observe_button_layout_changed(window, |_, window, _| window.refresh()),
            cx.observe_in(&shared.updates, window, |this, updates, window, cx| {
                let waiting = updates.read(cx).waiting().map(str::to_string);
                let told = std::mem::replace(&mut this.told, waiting.clone());
                // Where it is said already.
                let there = this.update_window.upgrade().is_some()
                    || this.settings.as_ref().is_some_and(|settings| settings.read(cx).page == Page::General);
                if let Some(version) = waiting.filter(|version| !there && told.as_ref() != Some(version)) {
                    let shell = cx.weak_entity();
                    let show = move |window: &mut Window, cx: &mut App| {
                        let _ = shell.update(cx, |this, cx| this.show_updates(false, window, cx));
                    };
                    Toast::new("update", Tone::You, format!("AgentMind {version} is ready"))
                        .about("It starts when AgentMind starts again.")
                        .act("Show", show)
                        .show(window, cx);
                }
                this.tell_status(cx);
                cx.notify();
            }),
        ]
    }

    fn read_name(&self, cx: &mut Context<Self>) {
        let (backend, name) = (self.shared.backend.clone(), self.shared.name.clone());
        cx.spawn(async move |this, cx| {
            // Without it, the sidebar says "This Mac", and Settings tells why.
            if let Ok(read) = cx.background_spawn(async move { backend.name() }).await {
                name.replace(Some(read));
                let _ = this.update(cx, |this, cx| this.sidebar.update(cx, |_, cx| cx.notify()));
            }
        })
        .detach();
    }

    /// One that was found is not asked again.
    fn look_for_starters(&self, cx: &mut Context<Self>) {
        if self.shared.held.get() {
            return;
        }
        for agent in STARTS.into_iter().filter(|agent| !self.shared.starters.borrow().contains(agent)) {
            let (backend, starters) = (self.shared.backend.clone(), self.shared.starters.clone());
            cx.spawn(async move |this, cx| {
                let starts = cx.background_spawn(async move { backend.look_for(agent) }).await;
                if !starts || starters.borrow().contains(&agent) {
                    return;
                }
                starters.borrow_mut().push(agent);
                starters.borrow_mut().sort_by_key(|agent| STARTS.iter().position(|each| each == agent));
                let _ = this.update(cx, |this, cx| this.board.update(cx, |_, cx| cx.notify()));
            })
            .detach();
        }
    }

    fn keep_place(&self, window: &Window, cx: &App) {
        let now = window.inner_window_bounds();
        let Bounds { origin, size } = now.get_bounds();
        let screen = window.display(cx).and_then(|screen| screen.uuid().ok()).map(|id| id.into_bytes());
        let maximized = matches!(now, WindowBounds::Maximized(_));
        let place = Place {
            screen,
            x: origin.x.into(),
            y: origin.y.into(),
            width: size.width.into(),
            height: size.height.into(),
            maximized,
        };
        self.shared.keep_layout(|layout| layout.window = Some(place), cx);
    }

    /// Every view that is drawn from its last picture reads the width too.
    fn widen(&mut self, to: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let mut layout = self.shared.layout.get();
        layout.sidebar_width = to.into();
        self.shared.layout.set(layout);
        layout.sidebar_width = self.shared.sidebar().into();
        self.shared.layout.set(layout);
        window.refresh();
        self.widening = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESTS).await;
            let _ = this.update(cx, |this, cx| {
                let save = this.shared.layout.get().save();
                cx.background_spawn(async move { save() }).detach();
            });
        });
    }

    fn refresh(&self) {
        let _ = self.changed.try_send(());
    }

    fn try_again(&self, id: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        parts::starts(parts::normal(id, "Try again"), assets::IconName::RefreshCw, self.trying).on_click(cx.listener(
            |this, _, _, cx| {
                this.trying = true;
                this.refresh();
                cx.notify();
            },
        ))
    }

    /// At once, and not only when the engine was read again.
    fn show_turns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(overview)) = &mut self.overview else { return };
        let mut sessions = self.said.clone();
        self.shared.drafts().show_turns(&mut sessions, now());
        if overview.sessions != sessions {
            overview.sessions = sessions;
            self.sort(false, window, cx);
            cx.notify();
        }
    }

    /// One quiet line for all sessions whose folder is gone that went to the archive in one step, also hundreds after
    /// an update. Taking the number only locks a counter.
    fn tell_gone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.shared.backend.gone_put_away();
        if gone == 0 || cfg!(test) {
            return;
        }
        let shell = cx.weak_entity();
        let show = move |window: &mut Window, cx: &mut App| {
            let _ = shell.update(cx, |this, cx| this.open_settings(Page::Archived, window, cx));
        };
        Toast::new("gone", Tone::Calm, words::gone_put_away(gone)).act("Show", show).show(window, cx);
    }

    pub fn show(&mut self, mut overview: Result<Overview, String>, window: &mut Window, cx: &mut Context<Self>) {
        self.trying = false;
        // What was read before is worth more than an error in its place.
        self.stale = overview.as_ref().err().filter(|_| matches!(self.overview, Some(Ok(_)))).cloned();
        if self.stale.is_some() {
            return cx.notify();
        }
        if let Ok(overview) = &overview {
            // Only a mirror of the engine: nothing to save.
            if let Some(marks) = &overview.marks {
                self.shared.kept().take(marks);
            }
            self.shared.wishes.update(cx, |list, cx| list.take(overview.wishes.clone(), cx));
            // Before the turns that only begin: one that does not start has not finished.
            notify::see(overview, &self.shared.layout, &self.shared.kept, cx);
            self.tell_gone(window, cx);
        }
        if let Ok(overview) = &mut overview {
            self.said.clone_from(&overview.sessions);
            self.shared.drafts().show_turns(&mut overview.sessions, now());
            self.shared
                .busy
                .borrow_mut()
                .see(&overview.sessions.iter().map(Session::itself).collect::<Vec<_>>(), now());
            if self.shared.kept().follow(&overview.sessions) {
                self.shared.save_kept(cx);
            }
        }
        if let (Some(Ok(before)), Ok(now)) = (&self.overview, &overview) {
            let (page, here) = (self.on_screen(cx), window.is_window_active());
            let mut kept = self.shared.kept();
            let moved = kept.moved(&before.sessions, &now.sessions);
            if kept.notice(&before.sessions, &now.sessions, page.as_deref(), here) || moved {
                drop(kept);
                self.shared.save_kept(cx);
            }
        }
        // After `moved`, which gives a chosen project its new name. Only for what is shown here: another device can
        // know the project.
        if let Ok(now) = &overview {
            self.shared.kept().known(&now.sessions, &now.projects);
            *self.shared.clock.borrow_mut() = (now.today.clone(), now.offset);
        }
        let first = self.overview.is_none();
        self.overview = Some(overview);
        self.sort(false, window, cx);
        self.come_back(window, cx);
        if first {
            // The menu can open the window with the search in it, before there is anything to find.
            self.find(cx);
            if let Some(open) = self.wanted.take() {
                self.open(open, window, cx);
            }
        }
        if self.writing {
            self.task.update(cx, |task, cx| task.refresh(window, cx));
        }
        self.arrive(window, cx);
        self.tell_status(cx);
        cx.notify();
    }

    /// Nothing while it is off. All of it is in memory, so this asks nobody and reads no file.
    fn tell_status(&self, cx: &mut Context<Self>) {
        if !self.shared.layout.get().status_bar {
            return;
        }
        let backend = &self.shared.backend;
        let of = |column| self.listed.iter().filter(move |s| Column::of(s) == column);
        let shown = self.shared.layout.get();
        let facts = Facts {
            left: status::left(&backend.known_left(), now()),
            need: of(Column::NeedsYou).map(|s| (s.id.clone(), s.title.clone())).collect(),
            working: of(Column::Working).count(),
            devices: backend.computers().into_iter().skip(1).map(|device| (device.name, device.online)).collect(),
            awake: backend.holds_awake(),
            update: self.shared.updates.read(cx).waiting().map(Into::into),
            sessions: !self.listed.is_empty(),
        }
        .shown(shown.status_limits, shown.status_sessions, shown.status_devices);
        self.status.update(cx, |bar, cx| bar.take(facts, cx));
    }

    /// A part of the bar was switched on or off in Settings.
    pub(super) fn retell_status(&mut self, cx: &mut Context<Self>) {
        self.tell_status(cx);
        cx.notify();
    }

    pub(super) fn toggle_status(&mut self, cx: &mut Context<Self>) {
        self.shared.keep_layout(|layout| layout.status_bar ^= true, cx);
        self.tell_status(cx);
        cx.notify();
    }

    fn with_panel(&self) -> Option<&Entity<SessionView>> {
        match &self.settings {
            Some(_) => None,
            None if self.writing => Some(&self.beside),
            None => self.session.as_ref(),
        }
    }

    fn on_screen(&self, cx: &App) -> Option<String> {
        self.session
            .as_ref()
            .filter(|_| !self.writing && self.settings.is_none())
            .map(|open| open.read(cx).session().id.clone())
    }

    /// `now` says that the person just asked for a change, so the rows move although the pointer is over them.
    fn sort(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(overview)) = &self.overview else { return };
        // The device with the session takes it out of the archive for every device. This shows it at once.
        self.shared.kept().wake(&overview.sessions);
        if now {
            self.shared.save_kept(cx);
        }
        self.sessions = self.shared.kept().named(&overview.sessions);
        // The page can still show a session that left the lists with its computer.
        let mut all: Vec<_> = self.sessions.iter().map(Session::itself).collect();
        self.shared.sessions.replace(all.clone());
        super::settings::fill_updates(&self.shared, cx);
        all.extend(self.shared.kept().named(&overview.apart));
        all.extend(self.sessions.iter().filter_map(|session| session.earlier_one()));
        self.listed = self.shared.kept().listed(&self.sessions);
        let listed = self.listed.clone();
        super::badge::listed(listed.clone());
        self.shared.show_badge(cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.show(listed.clone(), now, cx));
        self.needs.update(cx, |needs, cx| needs.show(&listed, window, cx));
        self.arrange(cx);
        if let Some(session) = &self.session {
            let id = |cx: &App| session.read(cx).session().id.clone();
            let before = id(cx);
            session.update(cx, |session, cx| session.update(&all, window, cx));
            if id(cx) != before && self.on_screen(cx).is_some() {
                let page = Go::Session(id(cx));
                self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(page, cx));
            }
        }
        // Put away by an agent or on another device. The one on screen stays until the person leaves it.
        let kept = self.shared.kept();
        let gone = |tab: &Entity<SessionView>| kept.archived.contains_key(&tab.read(cx).session().id);
        self.tabs.retain(|tab| Some(tab) == self.session.as_ref() || !gone(tab));
        drop(kept);
        self.list_tabs(cx);
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.show(self.sessions.clone(), cx));
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let (sessions, project) = (self.listed.clone(), self.project.clone());
        let today = self.overview.iter().flatten().map(|o| o.today.clone()).next().unwrap_or_default();
        self.board.update(cx, |board, cx| board.show(sessions, project, today, cx));
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_string();
        self.results.update(cx, |results, cx| results.search(query, &self.sessions, cx));
    }

    fn find_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.with_panel().map(|page| page.read(cx).root(cx)) {
            Some(Some(root)) => self.palette(Some(root), window, cx),
            Some(None) => Toast::new("no files", Tone::Calm, "The files are not known here").show(window, cx),
            None => Toast::new("no files", Tone::Calm, "Open a session first")
                .about("Its files are searched")
                .show(window, cx),
        }
    }

    fn palette(&mut self, among: Option<Root>, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let words = if among.is_some() { "Find a file by name…" } else { SEARCHES };
        self.search.update(cx, |search, cx| {
            search.set_placeholder(words, window, cx);
            search.set_value("", window, cx)
        });
        self.results.update(cx, |results, cx| results.look_among(among, cx));
        self.find(cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.put_away(cx));
        let search = self.search.clone();
        let results = self.results.clone();
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                search.focus_handle(cx).focus(window, cx);
            }
            let moved = results.clone();
            let dialog = dialog
                .w(theme::PALETTE)
                .margin_top(theme::PALETTE_TOP)
                .close_button(false)
                .entrance(DialogEntrance::None);
            dialog.p_0().rounded(theme::TRAY_RADIUS).bg(cx.theme().muted).child(
                results::palette(&search, &results, window, cx)
                    .id("search")
                    .role(Role::Group)
                    .aria_label("Search")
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

    fn menu(&self, window: &Window, cx: &App) -> menu::Now {
        let (page, sidebar) = (self.with_panel(), self.sidebar.read(cx));
        menu::Now {
            window: true,
            full: window.is_fullscreen(),
            sidebar: self.over || !folded(&self.shared, window),
            changes: page.map(|page| page.read(cx).changes_seen(window)),
            back: self.over
                || self.settings.is_some()
                || self.writing
                || self.session.is_some()
                || self.project.is_some(),
            previous: sidebar.beside(-1).is_some(),
            next: sidebar.beside(1).is_some(),
            closes: match (&self.settings, &self.session) {
                (Some(_), _) => Some("Close Settings"),
                _ if self.writing && !self.beside.read(cx).in_side(window, cx) => Some("Close New Task"),
                _ if self.writing => Some("Close Tab"),
                (None, open) => open.as_ref().map(|_| "Close Tab"),
            },
            update: self.shared.updates.read(cx).waiting().is_some(),
            status_bar: self.shared.layout.get().status_bar,
        }
    }

    fn waiting_elsewhere(&self, cx: &App) -> usize {
        let here = |s: &Session| match (&self.session, &self.project) {
            (Some(open), _) => open.read(cx).session().id == s.id,
            (None, Some(project)) => *project == s.project,
            (None, None) => true,
        };
        self.listed.iter().filter(|s| Column::of(s) == Column::NeedsYou && !here(s)).count()
    }

    /// What had the keyboard is gone, such as a button that went away with its row. Without it no key would work.
    fn regain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(GIVES_BACK).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let there = window.focused(cx).is_some_and(|focus| focus.is_rendered(window));
                if there || window.has_active_dialog(cx) {
                    return;
                }
                match (&this.settings, &this.session) {
                    (Some(settings), _) => settings.focus_handle(cx).focus(window, cx),
                    _ if this.writing => this.beside.update(cx, |page, cx| page.regain(window, cx)),
                    (None, Some(session)) => session.update(cx, |session, cx| session.regain(window, cx)),
                    (None, None) if this.asking => this.needs.focus_handle(cx).focus(window, cx),
                    (None, None) => this.board.focus_handle(cx).focus(window, cx),
                }
            });
        })
        .detach();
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
}
