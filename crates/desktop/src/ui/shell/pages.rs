//! Which page is on screen: from the board to a session, Settings or a new task, and back.

use super::{Page, Shell};
use crate::ui::parts::{Toast, Tone};
use crate::ui::session_menu::Asked;
use crate::ui::session_view::SessionView;
use crate::ui::settings::Settings;
use crate::ui::sidebar::Go;
use crate::ui::{OpenSession, folded};
use agentmind_desktop::graph::Session;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;

/// The toast about a new task. There is one at a time.
const TASK: &str = "task";

impl Shell {
    pub(in crate::ui) fn go(&mut self, go: Go, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn show_board(&mut self, project: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let page = project.clone().map_or(Go::Board, Go::Project);
        self.close_settings();
        self.session = None;
        self.project = project;
        self.writing = false;
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(page, cx));
        self.arrange(cx);
        self.board.focus_handle(cx).focus(window, cx);
        self.watch(window, cx);
        cx.notify();
    }

    pub(super) fn open(&mut self, open: OpenSession, window: &mut Window, cx: &mut Context<Self>) {
        let sessions = || self.sessions.iter();
        let Some(session) =
            sessions().find(|s| s.id == open.id).or_else(|| sessions().find(|s| s.is(&open.id))).map(Session::itself)
        else {
            // A click on a notification can open the window, before the sessions are read.
            self.wanted = self.overview.is_none().then_some(open);
            return;
        };
        let id = session.id.clone();
        let view = match &self.session {
            Some(view) => view.clone(),
            None => {
                let view = cx.new(|cx| SessionView::new(self.shared.clone(), session.clone(), window, cx));
                cx.subscribe_in(&view, window, |this, _, asked: &Asked, window, cx| this.asked(asked, window, cx))
                    .detach();
                cx.subscribe_in(&view, window, |this, _, open: &OpenSession, window, cx| {
                    this.open(open.clone(), window, cx)
                })
                .detach();
                view
            }
        };
        view.update(cx, |view, cx| view.open(session, open.hit, window, cx));
        self.seen(&id, cx);
        self.sidebar.update(cx, |sidebar, cx| sidebar.turn_to(Go::Session(id), cx));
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

    /// Whether they were open.
    fn close_settings(&mut self) -> bool {
        self.shared.listed.set(None);
        self.settings.take().is_some()
    }

    /// From Settings and from a new task to where they were opened, from a session to its board, and from one project's
    /// board to all of them.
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
        self.task.update(cx, |task, cx| {
            task.refresh(window, cx);
            task.focus(window, cx);
        });
        cx.notify();
    }

    /// Opens the session of a task that just started, once it has been read. Someone who went on to another page stays there.
    pub(super) fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.arrive(window, cx);
        let show = ("Show", Go::Task);
        match self.task.read(cx).told().cloned() {
            None => {}
            Some(_) if self.writing && self.settings.is_none() => {
                self.task.update(cx, |task, cx| task.focus(window, cx))
            }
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
