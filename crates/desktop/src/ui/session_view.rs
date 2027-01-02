mod header;
mod panel;
mod side;
mod tabs;

use super::agents::Agents;
use super::aside::{Aside, Does};
use super::background::Tasks;
use super::commits::Commits;
use super::composer::{Composer, Did};
use super::files::{ShowChanged, ShowFile};
use super::in_context::InContext;
use super::links::Rich;
use super::marks::Marks;
use super::named::Wants;
use super::new_task::NewTask;
use super::session_menu::{Asked, What};
use super::settings::Page;
use super::sidebar::Go;
use super::talks::{ShowTalk, Talks};
use super::terminal::Terminals;
use super::transcript::{AskAbout, Edited, OfTold, OpenFile, ShowBackground, Transcript};
use super::wishes::{self, OpenWish};
use super::{Back, OpenSession, Shared, buttons_at_right, now, still};
use crate::changes_view::{Arranged, Changes, Unchanged};
use crate::files_view::FilesView;
use crate::theme;
use agentmind_desktop::app::{Allowance, Detail};
use agentmind_desktop::drafts::Pending;
use agentmind_desktop::files::Root;
use agentmind_desktop::graph::{Hit, Session, State};
use agentmind_desktop::layout::TABS;
use agentmind_desktop::words;
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Changes,
    Commits,
    Files,
    Terminal,
    Agents,
    Context,
    Background,
    Aside,
    Talks,
    Wishes,
}

pub struct SessionView {
    shared: Shared,
    /// The page of a new task, in place of a conversation. `session` is then only what that task becomes.
    task: Option<Entity<NewTask>>,
    session: Arc<Session>,
    detail: Option<Detail>,
    failed: Option<String>,
    /// The commit or file that a search found, until the session was read.
    wanted: Option<Hit>,
    /// The changes were not asked for, because nobody could see them.
    unread: bool,
    card: panel::Card,
    detail_task: Task<()>,
    clock: Option<Task<()>>,
    pub transcript: Entity<Transcript>,
    rich: Rich,
    marks: Entity<Marks>,
    composer: Entity<Composer>,
    changes: Entity<Changes>,
    commits: Entity<Commits>,
    files: Entity<FilesView>,
    agents: Entity<Agents>,
    in_context: Entity<InContext>,
    background: Entity<Tasks>,
    aside: Entity<Aside>,
    talks: Entity<Talks>,
    wishes: Entity<wishes::Column>,
    /// While its tab was opened for this session.
    terminals: Option<(Entity<Terminals>, Subscription)>,
    /// By the number of `Tab`.
    open: [bool; TABS],
    panes: Entity<ResizableState>,
    /// In a narrow window: the changes are shown and not the conversation.
    on_changes: bool,
    /// Beside a new task the panel is open. It begins closed there, whatever the sessions have.
    beside_task: bool,
    whole: bool,
    /// The kinds of rows in the session panel of which all are shown.
    unfolded: Vec<&'static str>,
    panel_scroll: ScrollHandle,
    /// The one in front, unless it is closed.
    tab: Tab,
    tab_scroll: ScrollHandle,
    /// How wide the row of tabs is, and how far it can be scrolled.
    room: (Pixels, Pixels),
    /// The tab that was scrolled into view, and in how much room.
    reached: Cell<(Option<Tab>, Pixels)>,
    focus: FocusHandle,
    /// Of the right panel, for what in it takes no focus of its own.
    side: FocusHandle,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Asked> for SessionView {}
impl EventEmitter<OpenSession> for SessionView {}
impl EventEmitter<Go> for SessionView {}
impl EventEmitter<OpenWish> for SessionView {}

/// A message left the box, or one came back: what the lists say of its session can be another now.
pub struct Sends;

impl EventEmitter<Sends> for SessionView {}

pub struct CloseTab;

impl EventEmitter<CloseTab> for SessionView {}

impl SessionView {
    pub fn new(shared: Shared, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rich = Rich::new(cx);
        let transcript = cx.new(|cx| Transcript::new(shared.clone(), rich.clone(), ListAlignment::Bottom, cx));
        let marks = cx.new(|cx| Marks::new(shared.clone(), transcript.clone(), cx));
        let composer = cx.new(|cx| Composer::new(shared.clone(), window, cx));
        let [changes, of_commit] =
            [(); 2].map(|_| cx.new(|cx| Changes::new(shared.backend.clone(), shared.layout.get(), window, cx)));
        let commits = cx.new(|cx| Commits::new(shared.backend.clone(), of_commit.clone(), cx));
        let of_agent = cx.new(|cx| Transcript::new(shared.clone(), rich.clone(), ListAlignment::Top, cx));
        let agents = cx.new(|cx| Agents::new(shared.clone(), of_agent.clone(), cx));
        let files = cx.new(|cx| FilesView::new(shared.clone(), transcript.clone(), window, cx));
        let in_context = cx.new(|_| InContext::new(shared.clone()));
        let background = cx.new(|_| Tasks::new(shared.clone()));
        let aside = cx.new(|cx| Aside::new(shared.clone(), transcript.clone(), rich.clone(), window, cx));
        let talks = cx.new(|cx| Talks::new(shared.clone(), transcript.clone(), rich.clone(), cx));
        let wishes = cx.new(|cx| wishes::Column::new(shared.clone(), window, cx));
        transcript.update(cx, |transcript, _| transcript.talks = Some(talks.clone()));
        composer.update(cx, |composer, _| composer.inside = Some(in_context.clone()));
        let of_file = files.read(cx).rich.files.clone();
        let keep = |this: &mut Self, _: Entity<Changes>, arranged: &Arranged, cx: &mut Context<Self>| {
            this.shared.keep_layout(
                |layout| {
                    (layout.side_by_side, layout.wrap, layout.file_list) =
                        (arranged.side_by_side, arranged.wrap, arranged.file_list)
                },
                cx,
            )
        };
        let watch = vec![
            cx.subscribe_in(&composer, window, |this, _, did: &Did, window, cx| match did {
                Did::Left => {
                    cx.emit(Sends);
                    this.follow(cx);
                    this.transcript.update(cx, |t, cx| t.show_end(cx));
                }
                Did::Sent => {
                    cx.emit(Sends);
                    this.read(window, cx)
                }
                Did::Read => this.follow(cx),
                Did::Asked => this.show_context(window, cx),
                Did::Attached(line) => this.run_in_terminal(line.clone(), window, cx),
                Did::Aside(question, named) => this.ask_aside(question, named, window, cx),
                Did::SignIn => cx.emit(Go::Settings(Page::Agents)),
                Did::Restore => cx.emit(Asked { id: this.session.id.clone(), what: What::Restore, at: None }),
                Did::Archive => cx.emit(Asked { id: this.session.id.clone(), what: What::Archive, at: None }),
                Did::OtherAccount(at) => {
                    cx.emit(Asked { id: this.session.id.clone(), what: What::OtherAccount, at: at.clone() })
                }
                Did::Moved(id) => {
                    let new = this.shared.sessions.borrow().iter().find(|s| s.id == *id).cloned();
                    new.into_iter().for_each(|new| this.go_on(new, window, cx));
                    cx.emit(OpenSession { id: id.clone(), hit: None })
                }
            }),
            cx.subscribe_in(&aside, window, |this, _, does: &Does, window, cx| this.leave_aside(does, window, cx)),
            // The record can show a message that was on its way, in the same moment.
            cx.observe(&transcript, |this, _, cx| this.follow(cx)),
            cx.subscribe(&changes, keep),
            cx.subscribe(&of_commit, keep),
            cx.subscribe_in(&changes, window, Self::show_commits),
            cx.subscribe_in(&changes, window, |this, _, Unchanged(path, line), window, cx| {
                if this.tab == Tab::Changes && this.files.read(cx).here() {
                    this.read_file(&ShowFile { path: path.clone(), line: *line }, window, cx);
                }
            }),
            cx.subscribe_in(&transcript, window, |this, _, OpenFile(path), window, cx| {
                this.show_file(path, None, window, cx)
            }),
            cx.subscribe_in(&transcript, window, Self::show_skill),
            cx.subscribe_in(&composer, window, Self::show_skill),
            cx.subscribe_in(&aside, window, Self::show_skill),
            cx.subscribe_in(&wishes, window, Self::show_skill),
            cx.subscribe_in(&transcript, window, |this, _, _: &ShowBackground, window, cx| {
                let tab = if this.session.agents_working > 0 { Tab::Agents } else { Tab::Background };
                this.show_tab(tab, window, cx)
            }),
            cx.subscribe_in(&transcript, window, Self::run_block),
            cx.subscribe(&transcript, |_, _, open: &OpenSession, cx| cx.emit(open.clone())),
            cx.subscribe(&talks, |_, _, open: &OpenSession, cx| cx.emit(open.clone())),
            cx.observe(&talks, |_, _, cx| cx.notify()),
            cx.subscribe(&wishes, |_, _, open: &OpenWish, cx| cx.emit(open.clone())),
            // Their number stands on the tab.
            cx.observe(&shared.wishes, |_, _, cx| cx.notify()),
            cx.subscribe_in(&transcript, window, |this, _, ShowTalk(key): &ShowTalk, window, cx| {
                this.show_tab(Tab::Talks, window, cx);
                this.talks.update(cx, |talks, cx| talks.open(key.clone(), cx));
            }),
            cx.subscribe(&transcript, |_, _, asked: &Asked, cx| cx.emit(asked.clone())),
            cx.subscribe_in(&transcript, window, |this, _, of: &OfTold, window, cx| {
                this.composer.update(cx, |composer, cx| composer.of_told(of, window, cx));
            }),
            cx.subscribe_in(&transcript, window, |this, _, _: &Edited, window, cx| this.focus(window, cx)),
            cx.subscribe_in(&transcript, window, |this, _, AskAbout(answer): &AskAbout, window, cx| {
                this.ask_about(answer, window, cx)
            }),
            cx.subscribe_in(&of_agent, window, |this, _, OpenFile(path), window, cx| {
                this.show_file(path, None, window, cx)
            }),
            cx.subscribe_in(&rich.files, window, |this, _, ShowChanged(path, line), window, cx| {
                this.show_file(path, *line, window, cx)
            }),
            cx.subscribe_in(&rich.files, window, |this, _, file: &ShowFile, window, cx| {
                this.read_file(file, window, cx)
            }),
            cx.subscribe_in(&of_file, window, |this, _, file: &ShowFile, window, cx| this.read_file(file, window, cx)),
            cx.subscribe_in(&rich.files, window, |this, _, wants: &Wants, window, cx| this.wants(wants, window, cx)),
            cx.subscribe_in(&of_file, window, |this, _, wants: &Wants, window, cx| this.wants(wants, window, cx)),
            // Files can change without the session saying so, for example in the person's editor.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.unread = true;
                    cx.notify();
                }
            }),
            // The card of the ring shows them too.
            cx.observe(&in_context, |_, _, cx| cx.notify()),
            cx.observe(&changes, |_, _, cx| cx.notify()),
            cx.observe(&commits, |_, _, cx| cx.notify()),
            cx.observe(&background, |_, _, cx| cx.notify()),
            cx.observe(&agents, |this, agents, cx| {
                if this.tab == Tab::Agents && agents.read(cx).count().is_none() {
                    (this.tab, this.unread) = (Tab::Changes, true);
                }
                cx.notify();
            }),
        ];
        Self {
            open: shared.layout.get().tabs,
            shared,
            task: None,
            session,
            detail: None,
            failed: None,
            wanted: None,
            unread: false,
            card: Default::default(),
            detail_task: Task::ready(()),
            clock: None,
            transcript,
            rich,
            marks,
            composer,
            changes,
            commits,
            files,
            agents,
            in_context,
            background,
            aside,
            talks,
            wishes,
            terminals: None,
            panes: cx.new(|_| ResizableState::default()),
            on_changes: false,
            beside_task: false,
            whole: false,
            unfolded: Vec::new(),
            panel_scroll: ScrollHandle::new(),
            tab: Tab::Changes,
            tab_scroll: ScrollHandle::new(),
            room: Default::default(),
            reached: Default::default(),
            focus: cx.focus_handle(),
            side: cx.focus_handle(),
            _watch: watch,
        }
    }

    pub fn for_task(shared: Shared, task: Entity<NewTask>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(shared, Arc::default(), window, cx);
        this._watch.push(cx.observe_in(&task, window, |this, _, window, cx| this.follow_task(window, cx)));
        this._watch.push(cx.subscribe_in(&task, window, Self::show_skill));
        this.task = Some(task);
        this
    }

    pub fn root(&self, cx: &App) -> Option<Root> {
        self.files.read(cx).at.clone()
    }

    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    /// The tab in front of the right panel, by its number, for the next start.
    pub fn panel_tab(&self) -> usize {
        self.tab as usize
    }

    /// Only when it is open.
    pub fn turn_panel_to(&mut self, number: usize, cx: &mut Context<Self>) {
        const ALL: [Tab; TABS] = [
            Tab::Changes,
            Tab::Commits,
            Tab::Files,
            Tab::Terminal,
            Tab::Agents,
            Tab::Context,
            Tab::Background,
            Tab::Aside,
            Tab::Talks,
            Tab::Wishes,
        ];
        if let Some(tab) = ALL.get(number).filter(|tab| self.open[**tab as usize]) {
            self.tab = *tab;
            cx.notify();
        }
    }

    pub fn open(&mut self, session: Arc<Session>, hit: Option<Hit>, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(session, hit, window, cx);
        self.focus(window, cx);
    }

    fn turn_to(&mut self, session: Arc<Session>, hit: Option<Hit>, window: &mut Window, cx: &mut Context<Self>) {
        let message = hit.as_ref().and_then(|hit| hit.message);
        self.wanted = hit.filter(|_| message.is_none());
        self.detail = None;
        self.tab = Tab::Changes;
        self.whole = false;
        (self.unfolded, self.panel_scroll) = (Vec::new(), ScrollHandle::new());
        self.commits.update(cx, |commits, cx| commits.clear(cx));
        let agent = words::speaker(session.agent);
        self.transcript.update(cx, |t, cx| t.open(session.id.clone(), agent, message, cx));
        self.show(session, window, cx);
    }

    /// The same work goes on in another session, so what the page shows stays until there is more.
    fn go_on(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        self.shared.drafts().move_to(&self.session.id, &session.id);
        self.aside.update(cx, |aside, cx| aside.go_on(&session.id, cx));
        self.transcript.update(cx, |t, cx| t.go_on(session.id.clone(), words::speaker(session.agent), cx));
        self.show(session, window, cx);
    }

    fn show(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        (self.session, self.failed) = (session.clone(), None);
        // A shell starts only when somebody asks for it.
        (self.open[Tab::Terminal as usize], self.terminals) = (false, None);
        self.look_in(window, cx);
        self.list_wishes(window, cx);
        self.rich.card.update(cx, |card, cx| card.put_away(cx));
        self.agents.update(cx, |agents, cx| agents.show(&session, cx));
        self.background.update(cx, |background, cx| background.show(&session, cx));
        self.aside.update(cx, |aside, cx| aside.show(&session, window, cx));
        self.talks.update(cx, |talks, cx| talks.show(&session, cx));
        self.marks.update(cx, |m, cx| m.open(session.id.clone(), cx));
        self.composer.update(cx, |c, cx| c.show(session, window, cx));
        self.follow(cx);
        self.tab = self.shown(cx).unwrap_or(self.tab);
        self.read(window, cx);
        cx.notify();
    }

    pub fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    #[cfg(test)]
    pub fn aside(&self) -> &Entity<Aside> {
        &self.aside
    }

    pub fn watch(&mut self, seen: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.rich.card.update(cx, |card, cx| card.put_away(cx));
        self.composer.update(cx, |composer, _| composer.seen = seen);
        self.transcript.update(cx, |t, cx| t.watch(seen, cx));
        self.agents.update(cx, |agents, cx| agents.watch(seen, cx));
        if seen {
            // The panel can have changed on the page of another tab. It is the same on all of them.
            let (terminal, layout) = (self.open[Tab::Terminal as usize], self.shared.layout.get());
            self.open = layout.tabs;
            self.open[Tab::Terminal as usize] = terminal;
            self.panes = cx.new(|_| ResizableState::default());
            self.list_wishes(window, cx);
            self.changes.update(cx, |changes, cx| changes.take(layout, cx));
            if self.task.is_none() {
                self.follow(cx);
            }
        } else {
            // Nobody sees the seconds.
            self.clock = None;
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let composer = self.composer.read(cx);
        if let Some(task) = self.task.as_ref().filter(|_| !self.on_changes && !self.whole) {
            task.update(cx, |task, cx| task.focus(window, cx))
        } else if composer.open() && !self.on_changes && !self.whole {
            self.composer.clone().update(cx, |c, cx| c.focus(window, cx))
        } else {
            self.focus.focus(window, cx)
        }
    }

    /// A message that is edited keeps the keyboard while it is scrolled out of sight.
    pub fn regain(&self, window: &mut Window, cx: &mut App) {
        if !self.transcript.read(cx).edits(window, cx) {
            self.focus(window, cx);
        }
    }

    /// Moves the conversation by so many of its heights.
    pub fn scroll(&self, pages: f32, window: &mut Window, cx: &mut App) {
        if !self.covered(window) {
            self.transcript.update(cx, |t, cx| t.scroll(pages, window, cx));
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        // New task has no session, and shows only its message while it starts.
        if self.task.is_some() {
            return;
        }
        let (asked, turn) = (self.transcript.read(cx).asked(), self.transcript.read(cx).turn());
        let transcript = self.transcript.read(cx);
        let (permission, answering, ended) = (transcript.permission(), transcript.answering(), transcript.ended());
        let blocked = transcript.blocked();
        self.composer.update(cx, |c, cx| {
            c.works(turn, ended, cx);
            c.asks(permission, answering, cx);
            c.blocks(blocked, cx);
        });
        let pending = self.composer.update(cx, |c, cx| c.arrange(asked.as_deref(), cx));
        let working = self.shared.busy.borrow().line(&self.session, ended, now());
        // The agent has it, so its record shows it soon.
        let taken = pending.iter().any(|p| p.taken || p.goes_on.is_some());
        // One of another agent that says why it waits stands still until the queue changes, and then the page hears it.
        let lively = pending.iter().any(Pending::stirs) || working.is_some();
        let behind = words::meanwhile(&self.session);
        // Without a tab for it, it is a line and no button.
        let opens = self.session.agents_working > 0 || self.has_tab(Tab::Background, cx);
        let (working, behind) = if opens { (working, behind) } else { (working.or(behind), None) };
        self.transcript.update(cx, |t, cx| t.follow(pending, (working, behind), cx));
        if !lively {
            self.clock = None;
        } else if self.clock.is_none() {
            self.clock = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = this.update(cx, |this, cx| {
                    this.clock = None;
                    if taken {
                        this.transcript.update(cx, |t, cx| t.refresh(cx));
                    }
                    this.follow(cx);
                });
            }));
        }
    }

    pub fn update(&mut self, sessions: &[Arc<Session>], window: &mut Window, cx: &mut Context<Self>) {
        let known = sessions.iter().find(|s| s.id == self.session.id);
        // Another agent goes on with it, and the page with that one.
        if let (None, Some(chat)) = (known, sessions.iter().find(|s| s.is(&self.session.id))) {
            return self.go_on(chat.clone(), window, cx);
        }
        if let Some(now) = known.filter(|s| **s != self.session).cloned() {
            let spoke = now.at != self.session.at || now.latest != self.session.latest;
            let moved = now.folder != self.session.folder;
            self.session = now.clone();
            if moved {
                self.look_in(window, cx);
            }
            self.list_wishes(window, cx);
            let closed = !self.composer.read(cx).open();
            self.composer.update(cx, |c, cx| c.show(now, window, cx));
            // A session that just started takes text only a moment after its page opened.
            if closed && self.focus.is_focused(window) {
                self.focus(window, cx);
            }
            self.transcript.update(cx, |t, cx| t.refresh(cx));
            self.background.update(cx, |background, cx| background.show(&self.session, cx));
            self.aside.update(cx, |aside, cx| aside.show(&self.session, window, cx));
            if spoke {
                self.marks.update(cx, |m, cx| m.refresh(cx));
            }
            self.read(window, cx);
        } else {
            self.composer.update(cx, |c, cx| c.check(window, cx));
            // Its last message may have grown, or its turn may have ended.
            if !self.session.is_closed() && self.session.state != State::Elsewhere {
                self.transcript.update(cx, |t, cx| t.refresh(cx));
            } else {
                self.transcript.update(cx, |t, cx| t.look_for_tasks(cx));
            }
            // Why its computer cannot be reached can change without the session.
            if self.session.state == State::Elsewhere {
                self.show_changes(window, cx);
            }
        }
        self.follow(cx);
        self.agents.update(cx, |agents, cx| agents.show(&self.session, cx));
        self.talks.update(cx, |talks, cx| talks.show(&self.session, cx));
        cx.notify();
    }

    fn list_wishes(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.wishes.update(cx, |wishes, cx| wishes.show(self.session.clone(), window, cx));
    }

    /// Its files are where it works, and a session can move into a worktree.
    fn look_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session { id, computer, folder, .. } = &*self.session;
        let at = match computer {
            Some(_) => Some(Root::There(self.shared.backend.clone(), id.clone())),
            None => folder.clone().map(Root::Here),
        };
        self.files.update(cx, |files, cx| files.show(at.clone(), id, window, cx));
        self.rich.files.update(cx, |files, cx| files.open(at, computer.clone(), cx));
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), self.session.id.clone());
        let known = self.shared.drafts().known(&id);
        self.detail_task = cx.spawn_in(window, async move |this, cx| {
            let detail = cx.background_spawn(async move { backend.detail(&id) }).await;
            let _ = this.update_in(cx, |this, window, cx| match detail {
                Ok(detail) => {
                    let agent = this.session.agent;
                    let account = &this.session.account;
                    let own = |left: &&Allowance| Some(left.agent) == agent && left.account == *account;
                    let left = detail.left.iter().find(own).cloned();
                    this.composer.update(cx, |c, _| (c.usage, c.left) = (detail.usage.clone(), left));
                    let queue = (detail.queue.clone(), detail.sent.clone());
                    this.composer.update(cx, |c, cx| c.show_queue(queue, known, &detail.today, window, cx));
                    this.follow(cx);
                    this.rich.files.update(cx, |files, _| files.changed(&detail.files));
                    (this.detail, this.failed) = (Some(detail), None);
                    this.show_changes(window, cx);
                    this.show_wanted(window, cx);
                }
                Err(e) => {
                    eprintln!("agentmind: could not read the session: {e}");
                    this.failed = Some(e);
                    cx.notify();
                }
            });
        });
    }

    pub fn step_question(&mut self, step: isize, window: &Window, cx: &mut Context<Self>) {
        if !self.covered(window) {
            self.marks.update(cx, |m, cx| m.step(step, cx));
        }
    }

    /// The conversation can be read, and nothing lies over it.
    pub fn reads(&self, window: &Window) -> bool {
        self.task.is_none() && !self.covered(window)
    }

    fn covered(&self, window: &Window) -> bool {
        self.changes_seen(window) && (self.whole || self.narrow(window))
    }

    fn narrow(&self, window: &Window) -> bool {
        self.shared.page_width(window) < theme::NARROW
    }

    fn conversation(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        if let Some(task) = &self.task {
            if task.read(cx).sent().is_none() {
                return div().size_full().child(task.clone());
            }
            // Where the page of its session will have them, so that nothing moves when that opens.
            let above = div().relative().flex_1().min_h_0().child(still(&self.transcript, window));
            return v_flex()
                .relative()
                .size_full()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(above)
                .child(self.composer.read(cx).stand_in(cx));
        }
        // Not over the prompt box, where the person writes.
        let card = (self.panel_seen(window, cx) && self.panel_floats(window)).then(|| self.panel_card(cx));
        let above = div().relative().flex_1().min_h_0().child(still(&self.transcript, window)).children(card);
        self.composer
            .read(cx)
            .takes_files(v_flex())
            .relative()
            .size_full()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(above)
            .child(div().absolute().inset_0().child(still(&self.marks, window)))
            .child(self.composer.clone())
    }
}

impl Focusable for SessionView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SessionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.shared.layout.get();
        let narrow = self.narrow(window);
        let seen = self.changes_seen(window);
        let panel = self.panel_seen(window, cx);
        if (seen || panel) && self.unread {
            cx.on_next_frame(window, |this, window, cx| this.show_changes(window, cx));
        }
        if !seen
            && [
                self.changes.focus_handle(cx),
                self.commits.focus_handle(cx),
                self.files.focus_handle(cx),
                self.agents.focus_handle(cx),
                self.aside.focus_handle(cx),
                self.talks.focus_handle(cx),
                self.wishes.focus_handle(cx),
            ]
            .into_iter()
            .chain(self.terminals.as_ref().map(|(terminals, _)| terminals.focus_handle(cx)))
            .chain([self.side.clone()])
            .any(|handle| handle.is_focused(window))
        {
            // The window became too narrow for the panel. Without a focus on the page no key would work.
            cx.on_next_frame(window, |this, window, cx| this.focus(window, cx));
        }
        if panel && self.has_tab(Tab::Background, cx) {
            self.background.update(cx, |background, cx| background.look(cx));
        }
        let header = self.header(window, cx);
        let page = v_flex()
            .id("session-view")
            .track_focus(&self.focus)
            .size_full()
            .when(panel && self.panel_floats(window), |d| {
                d.on_action(cx.listener(|this, _: &Back, window, cx| this.toggle_panel(window, cx)))
            })
            .child(self.rich.card.clone());
        if !seen || narrow || self.whole {
            let body = if seen { self.side(window, cx) } else { self.conversation(window, cx) };
            let column = (panel && !self.panel_floats(window)).then(|| self.panel_column(cx));
            let body = div().flex().size_full().child(div().flex_1().min_w_0().h_full().child(body)).children(column);
            return page.child(header).child(div().flex_1().min_h_0().child(body));
        }
        let side = self.side(window, cx);
        // The changes reach the top of the page, unless the window's own buttons are there.
        let (above, inside) = if buttons_at_right(window, cx) { (Some(header), None) } else { (None, Some(header)) };
        let (shared, view) = (self.shared.clone(), cx.entity());
        let edge = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.click_count == 2 {
                        view.update(cx, |this, cx| this.usual_width(event.position.x, window, cx));
                    }
                })
            },
        );
        page.children(above).child(
            div().flex_1().min_h_0().child(edge.absolute().size_0()).child(
                h_resizable("panes")
                    .with_state(&self.panes)
                    .on_resize(move |panes, _, cx| {
                        let sizes = panes.read(cx).sizes().clone();
                        if let [_, changes] = sizes[..] {
                            shared.keep_layout(|layout| layout.changes_width = changes.into(), cx);
                        }
                    })
                    .child(
                        resizable_panel().size_range(theme::SMALLEST_CONVERSATION..Pixels::MAX).child(
                            v_flex()
                                .size_full()
                                .children(inside)
                                .child(div().flex_1().min_h_0().child(self.conversation(window, cx))),
                        ),
                    )
                    .child(
                        resizable_panel()
                            .size(px(layout.changes_width))
                            .size_range(theme::SMALLEST_CONVERSATION..Pixels::MAX)
                            .child(side),
                    ),
            ),
        )
    }
}
