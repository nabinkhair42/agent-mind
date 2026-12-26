//! The window's frame: the sidebar, and the page beside it.

mod asked;
mod pages;
mod window_buttons;

use super::board::Board;
use super::menu::{self, ShowBoard};
use super::new_task::{Ended, NewTask as TaskPage};
use super::parts::{self, Toast, Tone};
use super::results::{self, Results};
use super::session_menu::Asked;
use super::session_view::SessionView;
use super::settings::{Page, Settings};
use super::sidebar::{Go, Sidebar};
use super::{Back, NewTask, NextQuestion, NextSession, OpenSession, OpenSettings, PreviousQuestion, PreviousSession, Search, Shared, ToggleChanges, ToggleSidebar, folded, header, in_bar, now, still, toggle_at};
use crate::theme;
use agentmind_desktop::app::{AgentState, Overview};
use agentmind_desktop::board::Column;
use agentmind_desktop::graph::Session;
use agentmind_desktop::import::Import;
use agentmind_desktop::layout::{Look, Place};
use agentmind_desktop::settings::look;
use agentmind_desktop::task::STARTS;
use agentmind_desktop::words;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::{ActiveTheme as _, InteractiveElementExt as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;
pub use window_buttons::{WINDOW_BUTTON, window_button, window_buttons};

/// "2 min" on a card must not stay "2 min".
const CLOCK: Duration = Duration::from_secs(30);

/// One step of an agent is told more than once: when it was read, and when the graph changed. All are one reading.
const TOLD: Duration = Duration::from_millis(50);

/// How often new sessions appear while the first reading runs.
const FILLS: Duration = Duration::from_secs(1);

/// How long the window stays where it is before its place is kept.
const RESTS: Duration = Duration::from_millis(500);

/// The edge of the sidebar is dragged.
struct Edge;

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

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
    /// The sidebar just got this width, which is kept once it rests.
    widening: Task<()>,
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
                    cx.background_executor().timer(TOLD).await;
                    let _ = changes.try_recv();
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
        let this = Self { shared, overview: None, import: None, sessions: Vec::new(), listed: Vec::new(), stale: None, task, writing: false, project: None, sidebar, over: false, toggle: cx.focus_handle(), board, results, session: None, settings: None, search, changed, told: None, _reading: reading, placing: Task::ready(()), widening: Task::ready(()), trying: false, _watch: watch };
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
                starters.borrow_mut().sort_by_key(|agent| STARTS.iter().position(|each| each == agent));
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
                let layout = this.shared.layout.get();
                cx.background_spawn(async move { layout.save() }).detach();
            });
        });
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
            self.shared.busy.borrow_mut().see(&overview.sessions.iter().map(Session::itself).collect::<Vec<_>>(), now());
            if self.shared.kept().follow(&overview.sessions) {
                self.shared.save_kept(cx);
            }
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
        let mut all: Vec<_> = self.sessions.iter().map(Session::itself).collect();
        self.shared.sessions.replace(all.clone());
        all.extend(self.shared.kept().named(&overview.apart));
        all.extend(self.sessions.iter().filter_map(|session| session.earlier_one()));
        self.listed = self.shared.kept().listed(&self.sessions);
        let listed = self.listed.clone();
        self.sidebar.update(cx, |sidebar, cx| sidebar.show(listed, now, cx));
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
        let sidebar = div().flex_none().w(self.shared.sidebar()).h_full().child(still(&self.sidebar, window));
        let words = if beside || over { "Hide the sidebar" } else { "Show the sidebar" };
        let waiting = if beside || over { 0 } else { self.waiting_elsewhere(cx) };
        let label = match waiting {
            0 => words.to_string(),
            1 => format!("{words}. 1 other session needs you"),
            n => format!("{words}. {n} other sessions need you"),
        };
        let dot = (waiting > 0).then(|| div().absolute().top(px(6.)).right(px(5.)).child(parts::sign(Tone::You, cx)));
        // First for the keyboard, although it is drawn last, over the top row of the sidebar or of the page.
        let toggle = parts::untold("sidebar-toggle", Icon::new(IconName::PanelLeft).text_color(theme::label(cx.theme())), words)
            .size(theme::TOGGLE)
            .track_focus(&self.toggle)
            .tab_index(-1)
            .accessibility_label(label)
            .aria_expanded(beside || over)
            .on_click(cx.listener(|this, _, window, cx| this.fold(window, cx)));
        let toggle = parts::keyed(toggle, words, &ToggleSidebar, cx);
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
            .on_drag_move(cx.listener(|this, moved: &DragMoveEvent<Edge>, window, cx| this.widen(moved.event.position.x + px(1.), window, cx)))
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
            .when(beside || over, |d| {
                let handle = resize_handle("sidebar-edge", Axis::Horizontal).on_drag(Edge, |_, _, _, cx| cx.new(|_| Edge));
                let handle = handle.on_double_click(cx.listener(|this, _, window, cx| this.widen(theme::SIDEBAR, window, cx)));
                d.child(div().absolute().top_0().left(self.shared.sidebar() - px(1.)).h_full().w_0().child(handle))
            })
            .child(h_flex().absolute().top_0().left_0().occlude().children(at_left))
            .child(super::picture::place(cx))
            .child(div().absolute().top((theme::HEADER - theme::TOGGLE) / 2.).left(toggle_at(window, cx)).occlude().child(toggle).children(dot))
    }
}
