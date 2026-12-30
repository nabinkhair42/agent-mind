use super::{Page, Shell};
use crate::ui::parts::{Toast, Tone};
use crate::ui::session_menu::Asked;
use crate::ui::session_view::{CloseTab, SessionView};
use crate::ui::settings::Settings;
use crate::ui::sidebar::Go;
use crate::ui::update_window::UpdateWindow;
use crate::ui::updates::VERSION;
use crate::ui::wishes::OpenWish;
use crate::ui::{OpenSession, folded};
use agentmind_desktop::graph::Session;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;

/// The toast about a new task. There is one at a time.
const TASK: &str = "task";

/// shortcut: with more tabs than this the oldest one goes, close the one unused for longest if people miss it.
const TABS: usize = 12;

impl Shell {
    pub(in crate::ui) fn go(&mut self, go: Go, window: &mut Window, cx: &mut Context<Self>) {
        self.over = false;
        self.leave_sidebar(window, cx);
        match go {
            Go::NewTask => {
                self.task.update(cx, |task, cx| task.go_on_from(None, window, cx));
                self.new_task(window, cx)
            }
            Go::Task => self.new_task(window, cx),
            Go::Search => self.palette(None, window, cx),
            Go::Board => self.show_board(None, window, cx),
            Go::Project(name) => self.show_board(Some(name), window, cx),
            Go::Session(id) => self.open(OpenSession { id, hit: None }, window, cx),
            Go::Settings(page) => self.open_settings(page, window, cx),
            Go::Back => self.back(window, cx),
            // The sidebar opens them itself.
            Go::More | Go::Rest(_) => {}
        }
    }

    pub(super) fn show_board(&mut self, project: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let page = project.clone().map_or(Go::Board, Go::Project);
        self.close_settings();
        self.leave(window, cx);
        self.project = project;
        self.writing = false;
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(page, cx));
        self.arrange(cx);
        self.board.focus_handle(cx).focus(window, cx);
        self.watch(window, cx);
        cx.notify();
    }

    /// It stops listening now: two pages of one session take its stream from each other.
    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session.take().inspect(|view| view.update(cx, |view, cx| view.watch(false, window, cx)));
    }

    pub(super) fn open(&mut self, open: OpenSession, window: &mut Window, cx: &mut Context<Self>) {
        let sessions = || self.sessions.iter();
        let Some(session) = sessions()
            .find(|s| s.id == open.id)
            .or_else(|| sessions().find(|s| s.is(&open.id)))
            .map(Session::itself)
            // One that left the lists with its computer still has its tab.
            .or_else(|| self.tab_of(&open.id, cx).map(|view| view.read(cx).session().clone()))
        else {
            // A click on a notification can open the window, before the sessions are read.
            self.wanted = self.overview.is_none().then_some(open);
            return;
        };
        let id = session.id.clone();
        let known = self.tab_of(&id, cx).or_else(|| session.earlier.iter().find_map(|id| self.tab_of(id, cx)));
        if self.session != known {
            self.leave(window, cx);
        }
        let again = known.is_some() && open.hit.is_none();
        let view = match known {
            Some(view) => view,
            None => {
                let view = cx.new(|cx| SessionView::new(self.shared.clone(), session.clone(), window, cx));
                cx.subscribe_in(&view, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx))
                    .detach();
                cx.subscribe_in(&view, window, |this, _, open: &OpenSession, window, cx| {
                    this.open(open.clone(), window, cx)
                })
                .detach();
                cx.subscribe_in(&view, window, |this, _, OpenWish { id, project }: &OpenWish, window, cx| {
                    this.begin_in(project, Some(id.clone()), window, cx)
                })
                .detach();
                cx.subscribe_in(&view, window, |this, _, _: &CloseTab, window, cx| this.close_tab(window, cx)).detach();
                if self.tabs.len() == TABS {
                    self.tabs.remove(0);
                }
                self.tabs.push(view.clone());
                view
            }
        };
        if again {
            view.update(cx, |view, cx| view.focus(window, cx));
        } else {
            view.update(cx, |view, cx| view.open(session, open.hit, window, cx));
        }
        self.seen(&id, cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(Go::Session(id), cx));
        self.close_settings();
        (self.session, self.writing) = (Some(view), false);
        if again {
            // What happened since the person left it.
            self.sort(false, window, cx);
        } else {
            self.list_tabs(cx);
        }
        self.open_tab(cx).iter().for_each(|at| self.shared.tab_row.scroll_to_item(*at));
        self.watch(window, cx);
        cx.notify();
    }

    pub(super) fn tab_of(&self, id: &str, cx: &App) -> Option<Entity<SessionView>> {
        self.tabs.iter().find(|tab| tab.read(cx).session().id == id).cloned()
    }

    fn row_of_tabs(&self, cx: &App) -> Vec<Entity<SessionView>> {
        let project = self.session.as_ref().map(|open| open.read(cx).session().project.clone());
        self.tabs.iter().filter(|tab| Some(&tab.read(cx).session().project) == project.as_ref()).cloned().collect()
    }

    pub(super) fn list_tabs(&self, cx: &App) {
        let known = self.shared.sessions.borrow();
        let now = |tab: &Entity<SessionView>| {
            let session = tab.read(cx).session();
            known.iter().find(|s| s.is(&session.id)).unwrap_or(session).clone()
        };
        self.shared.tabs.replace(self.row_of_tabs(cx).iter().map(now).collect());
    }

    /// The caller leaves the page that shows one of them.
    pub(super) fn drop_tabs(&mut self, ids: &[String], cx: &App) {
        self.tabs.retain(|tab| !ids.contains(&tab.read(cx).session().id));
        self.list_tabs(cx);
    }

    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.with_panel().cloned() {
            Some(page) if page.read(cx).in_side(window, cx) => page.update(cx, |page, cx| page.close_front(window, cx)),
            _ if self.settings.is_some() || self.writing => self.back(window, cx),
            _ => self.close_tab(window, cx),
        }
    }

    fn close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(open)) = (self.open_tab(cx), self.session.clone()) else { return };
        self.tabs.retain(|tab| *tab != open);
        let left = self.row_of_tabs(cx);
        match left.get(at).or(left.last()).map(|tab| tab.read(cx).session().id.clone()) {
            Some(id) => self.open(OpenSession { id, hit: None }, window, cx),
            None => self.show_board(self.project.clone(), window, cx),
        }
    }

    fn open_tab(&self, cx: &App) -> Option<usize> {
        let open = self.session.as_ref()?;
        self.row_of_tabs(cx).iter().position(|tab| tab == open)
    }

    pub(super) fn step_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), row) = (self.open_tab(cx), self.row_of_tabs(cx)) else { return };
        let next = (at as isize + step).rem_euclid(row.len() as isize) as usize;
        let id = row[next].read(cx).session().id.clone();
        self.open(OpenSession { id, hit: None }, window, cx);
    }

    /// Settings and a new task cover the open session, and then nobody sees what its agent does.
    fn watch(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing && self.settings.is_none() {
            Toast::close(&TASK.into(), window, cx);
        } else if self.task.read(cx).starts() {
            self.tell(Tone::Busy, "Starting the task", "", ("Show", Go::Task), window, cx);
        }
        let seen = !self.writing && self.settings.is_none();
        self.session.iter().for_each(|view| view.update(cx, |view, cx| view.watch(seen, window, cx)));
        // The question of the page that they left.
        cx.defer_in(window, |this, window, cx| this.ask_approvals(window, cx));
    }

    fn seen(&self, id: &str, cx: &App) {
        if self.shared.kept().unread.remove(id) {
            self.shared.save_kept(cx);
        }
    }

    pub(super) fn open_settings(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        match &self.settings {
            Some(settings) => settings.update(cx, |settings, cx| settings.turn_to(page, window, cx)),
            None => {
                let settings = cx.new(|cx| Settings::new(self.shared.clone(), self.sessions.clone(), page, window, cx));
                cx.subscribe_in(&settings, window, |this, _, go: &Go, window, cx| this.go(go.clone(), window, cx))
                    .detach();
                cx.subscribe_in(&settings, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx))
                    .detach();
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

    /// `after` is about the version that runs, after an update.
    pub(in crate::ui) fn show_updates(&mut self, after: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            self.update_window = UpdateWindow::open(&self.shared, after, window, cx);
        }
    }

    /// Once after an update, by itself. Only over the board and while no field has the keyboard, so it hides no question
    /// of an agent and takes no key from somebody who writes. Until then it waits.
    pub(super) fn show_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = !matches!(&self.overview, Some(Ok(overview)) if overview.approvals.is_empty());
        let away = self.session.is_some() || self.writing || self.settings.is_some();
        if asked || away || !self.shared.kept().has_news() || window.has_active_dialog(cx) {
            return;
        }
        if window.focused_input(cx).is_none() {
            self.shared.kept().news = VERSION.into();
            self.shared.save_kept(cx);
            self.show_updates(true, window, cx);
        }
    }

    /// Whether they were open.
    fn close_settings(&mut self) -> bool {
        self.shared.listed.set(None);
        self.settings.take().is_some()
    }

    pub(super) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.close_settings();
        self.writing = true;
        self.watch(window, cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(Go::NewTask, cx));
        self.task.update(cx, |task, cx| task.refresh(window, cx));
        self.beside.update(cx, |page, cx| page.write(window, cx));
        cx.notify();
    }

    /// Someone who went on to another page stays there.
    pub(super) fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let started = self.task.read(cx).session().and_then(|id| self.sessions.iter().find(|s| s.id == id));
        let Some(session) = started.cloned() else { return };
        let (id, title) = (session.id.clone(), session.title.clone());
        let next = self.task.read(cx).next().is_some();
        // With another task to come, the page and its panel stay with that one.
        let stood = (!next).then(|| self.beside.update(cx, |page, cx| page.hand_on(&session, window, cx)));
        self.task.update(cx, |task, cx| task.finish(None, window, cx));
        if self.writing && self.settings.is_none() {
            if let Some(stood) = stood {
                self.open(OpenSession { id, hit: None }, window, cx);
                return self.in_page(cx, |page, cx| page.stand(stood, window, cx));
            }
            // The person chose what comes next meanwhile, and stays to write it.
            self.focus_task(window, cx);
        }
        self.tell(Tone::Good, "Task started", title, ("Open", Go::Session(id)), window, cx);
    }

    fn focus_task(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.beside.read(cx).in_side(window, cx) {
            self.beside.update(cx, |page, cx| page.focus(window, cx));
        }
    }

    pub(super) fn ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.arrive(window, cx);
        let show = ("Show", Go::Task);
        match self.task.read(cx).told().cloned() {
            None => {}
            Some(_) if self.writing && self.settings.is_none() => self.focus_task(window, cx),
            Some(Ok(good)) => self.tell(Tone::Good, "Task started", good, show, window, cx),
            Some(Err(why)) => self.tell(Tone::Bad, "The task did not start", why, show, window, cx),
        }
    }

    fn tell(
        &self,
        tone: Tone,
        title: &'static str,
        about: impl Into<SharedString>,
        (verb, go): (&'static str, Go),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let act = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.go(go.clone(), window, cx));
        };
        Toast::new(TASK, tone, title).about(about).act(verb, act).show(window, cx);
    }

    pub(super) fn step(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.sidebar.read(cx).beside(step) {
            self.open(OpenSession { id, hit: None }, window, cx);
        }
    }

    pub(super) fn scroll(&mut self, pages: f32, window: &mut Window, cx: &mut Context<Self>) {
        match (&self.settings, &self.session) {
            (Some(settings), _) => settings.update(cx, |settings, cx| settings.scroll(pages, cx)),
            (None, Some(session)) if !self.writing => {
                session.update(cx, |session, cx| session.scroll(pages, window, cx))
            }
            _ => cx.propagate(),
        }
    }

    pub(super) fn step_question(&mut self, step: isize, window: &Window, cx: &mut Context<Self>) {
        if let Some(session) = self.session.as_ref().filter(|_| !self.writing && self.settings.is_none()) {
            session.update(cx, |session, cx| session.step_question(step, window, cx));
        }
    }
}
