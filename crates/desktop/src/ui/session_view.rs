//! The page of one session: the conversation and its changes.

mod header;
mod side;
mod tabs;

use super::agents::Agents;
use super::commits::Commits;
use super::composer::{Composer, Did};
use super::files::{ShowChanged, ShowFile};
use super::in_context::InContext;
use super::links::Rich;
use super::marks::Marks;
use super::session_menu::{Asked, What};
use super::terminal::Terminals;
use super::transcript::{Edited, OpenFile, Transcript};
use super::{OpenSession, Shared, folded, now, still};
use crate::changes_view::{Arranged, Changes, Unchanged};
use crate::files_view::FilesView;
use crate::theme;
use agentmind_desktop::app::{Allowance, Detail};
use agentmind_desktop::files::Root;
use agentmind_desktop::graph::{Hit, Session, State};
use agentmind_desktop::words;
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;
use header::buttons_at_right;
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
}

pub struct SessionView {
    shared: Shared,
    session: Arc<Session>,
    detail: Option<Detail>,
    /// Why it could not be read, while there is none.
    failed: Option<String>,
    /// The commit or file that a search found, until the session was read.
    wanted: Option<Hit>,
    /// The changes were not asked for, because nobody could see them.
    unread: bool,
    detail_task: Task<()>,
    /// Counts the seconds while the agent works or takes a message.
    clock: Option<Task<()>>,
    transcript: Entity<Transcript>,
    /// What the texts of both conversations share.
    rich: Rich,
    marks: Entity<Marks>,
    composer: Entity<Composer>,
    changes: Entity<Changes>,
    commits: Entity<Commits>,
    files: Entity<FilesView>,
    agents: Entity<Agents>,
    in_context: Entity<InContext>,
    /// While its tab was opened for this session.
    terminals: Option<(Entity<Terminals>, Subscription)>,
    /// The person asked for it in this session, so it has a tab.
    with_context: bool,
    panes: Entity<ResizableState>,
    /// In a narrow window: the changes are shown and not the conversation.
    on_changes: bool,
    /// The person gave the panel the whole width.
    whole: bool,
    tab: Tab,
    tab_scroll: ScrollHandle,
    /// How wide the row of tabs is, and how far it can be scrolled.
    room: (Pixels, Pixels),
    /// The tab that was scrolled into view, and in how much room.
    reached: Cell<(Option<Tab>, Pixels)>,
    focus: FocusHandle,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Asked> for SessionView {}
impl EventEmitter<OpenSession> for SessionView {}

impl SessionView {
    pub fn new(shared: Shared, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rich = Rich::new(cx);
        let transcript = cx.new(|cx| Transcript::new(shared.clone(), rich.clone(), ListAlignment::Bottom, cx));
        let marks = cx.new(|cx| Marks::new(shared.clone(), transcript.clone(), cx));
        let composer = cx.new(|cx| Composer::new(shared.clone(), window, cx));
        let [changes, of_commit] =
            [(); 2].map(|_| cx.new(|cx| Changes::new(shared.backend.clone(), shared.layout.get(), window, cx)));
        let commits = cx.new(|cx| Commits::new(of_commit.clone(), cx));
        let of_agent = cx.new(|cx| Transcript::new(shared.clone(), rich.clone(), ListAlignment::Top, cx));
        let agents = cx.new(|cx| Agents::new(shared.clone(), of_agent.clone(), cx));
        let files = cx.new(|cx| FilesView::new(shared.clone(), transcript.clone(), window, cx));
        let in_context = cx.new(|_| InContext::new(shared.clone()));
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
                    this.follow(cx);
                    this.transcript.update(cx, |t, cx| t.show_end(cx));
                }
                Did::Sent => this.read(window, cx),
                Did::Read => this.follow(cx),
                Did::Asked => this.show_context(window, cx),
                Did::Attached(line) => this.run_in_terminal(line.clone(), window, cx),
                Did::Restore => cx.emit(Asked { id: this.session.id.clone(), what: What::Restore, at: None }),
                Did::OtherAccount(at) => {
                    cx.emit(Asked { id: this.session.id.clone(), what: What::OtherAccount, at: at.clone() })
                }
                Did::Moved(id) => cx.emit(OpenSession { id: id.clone(), hit: None }),
            }),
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
            cx.subscribe(&transcript, |_, _, open: &OpenSession, cx| cx.emit(open.clone())),
            cx.subscribe(&transcript, |_, _, asked: &Asked, cx| cx.emit(asked.clone())),
            cx.subscribe_in(&transcript, window, |this, _, _: &Edited, window, cx| this.focus(window, cx)),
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
            // Files can change without the session saying so, for example in the person's editor.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.unread = true;
                    cx.notify();
                }
            }),
            // The card of the ring shows them too.
            cx.observe(&in_context, |_, _, cx| cx.notify()),
            // The tab says how many there are.
            cx.observe(&changes, |_, _, cx| cx.notify()),
            cx.observe(&commits, |_, _, cx| cx.notify()),
            cx.observe(&agents, |this, agents, cx| {
                if this.tab == Tab::Agents && agents.read(cx).count().is_none() {
                    this.tab = Tab::Changes;
                }
                cx.notify();
            }),
        ];
        Self {
            shared,
            session,
            detail: None,
            failed: None,
            wanted: None,
            unread: false,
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
            terminals: None,
            with_context: false,
            panes: cx.new(|_| ResizableState::default()),
            on_changes: false,
            whole: false,
            tab: Tab::Changes,
            tab_scroll: ScrollHandle::new(),
            room: Default::default(),
            reached: Default::default(),
            focus: cx.focus_handle(),
            _watch: watch,
        }
    }

    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub fn open(&mut self, session: Arc<Session>, hit: Option<Hit>, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(session, hit, window, cx);
        self.focus(window, cx);
    }

    fn turn_to(&mut self, session: Arc<Session>, hit: Option<Hit>, window: &mut Window, cx: &mut Context<Self>) {
        self.session = session.clone();
        let message = hit.as_ref().and_then(|hit| hit.message);
        (self.wanted, self.failed) = (hit.filter(|_| message.is_none()), None);
        self.detail = None;
        self.tab = Tab::Changes;
        self.whole = false;
        (self.with_context, self.terminals) = (false, None);
        self.commits.update(cx, |commits, cx| commits.clear(cx));
        let agent = words::speaker(session.agent);
        let at = match &session.computer {
            Some(_) => Some(Root::There(self.shared.backend.clone(), session.id.clone())),
            None => session.folder.clone().map(Root::Here),
        };
        self.files.update(cx, |files, cx| files.show(at.clone(), window, cx));
        self.rich.files.update(cx, |files, cx| files.open(at, session.computer.clone(), cx));
        self.rich.card.update(cx, |card, cx| card.put_away(cx));
        self.transcript.update(cx, |t, cx| t.open(session.id.clone(), agent, message, cx));
        self.agents.update(cx, |agents, cx| agents.show(&session, cx));
        self.marks.update(cx, |m, cx| m.open(session.id.clone(), cx));
        self.composer.update(cx, |c, cx| c.show(session, window, cx));
        self.follow(cx);
        self.read(window, cx);
        cx.notify();
    }

    /// Whether somebody sees this page, or another one covers it.
    pub fn watch(&self, seen: bool, cx: &mut App) {
        self.rich.card.update(cx, |card, cx| card.put_away(cx));
        self.transcript.update(cx, |t, cx| t.watch(seen, cx));
        self.agents.update(cx, |agents, cx| agents.watch(seen, cx));
    }

    /// The cursor goes to the follow-up box when it takes text, so typing works at once.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let composer = self.composer.read(cx);
        if composer.open() && !self.on_changes && !self.whole {
            self.composer.clone().update(cx, |c, cx| c.focus(window, cx))
        } else {
            self.focus.focus(window, cx)
        }
    }

    /// Puts each message of the person where it stands now: on the tray, or below the conversation.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let (asked, turn) = (self.transcript.read(cx).asked(), self.transcript.read(cx).turn());
        let (permission, answering) = (self.transcript.read(cx).permission(), self.transcript.read(cx).answering());
        self.composer.update(cx, |c, cx| {
            c.works(turn, cx);
            c.asks(permission, answering, cx);
        });
        let pending = self.composer.update(cx, |c, cx| c.arrange(asked.as_deref(), cx));
        let working = self.shared.busy.borrow().line(&self.session, now());
        // The agent has it, so its record shows it soon.
        let taken = pending.iter().any(|p| p.says.is_empty());
        let lively = !pending.is_empty() || working.is_some();
        let working = working.or_else(|| words::behind(&self.session));
        self.transcript.update(cx, |t, cx| t.follow(pending, working, cx));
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

    /// Something changed on this computer. Only what belongs to this session is read again.
    pub fn update(&mut self, sessions: &[Arc<Session>], window: &mut Window, cx: &mut Context<Self>) {
        let known = sessions.iter().find(|s| s.id == self.session.id);
        // Another agent goes on with it, and the page with that one.
        if let (None, Some(chat)) = (known, sessions.iter().find(|s| s.is(&self.session.id))) {
            self.shared.drafts().move_text(&self.session.id, &chat.id);
            return self.turn_to(chat.clone(), None, window, cx);
        }
        if let Some(now) = known.filter(|s| **s != self.session).cloned() {
            let spoke = now.at != self.session.at || now.latest != self.session.latest;
            self.session = now.clone();
            let closed = !self.composer.read(cx).open();
            self.composer.update(cx, |c, cx| c.show(now, window, cx));
            // A session that just started takes text only a moment after its page opened.
            if closed && self.focus.is_focused(window) {
                self.focus(window, cx);
            }
            self.transcript.update(cx, |t, cx| t.refresh(cx));
            if spoke {
                self.marks.update(cx, |m, cx| m.refresh(cx));
            }
            self.read(window, cx);
        } else {
            self.composer.update(cx, |c, cx| c.check(window, cx));
            // Its last message may have grown, or its turn may have ended.
            if !self.session.is_closed() && self.session.state != State::Elsewhere {
                self.transcript.update(cx, |t, cx| t.refresh(cx));
            }
            // Why its computer cannot be reached can change without the session.
            if self.session.state == State::Elsewhere {
                self.show_changes(window, cx);
            }
        }
        self.follow(cx);
        self.agents.update(cx, |agents, cx| agents.show(&self.session, cx));
        cx.notify();
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), self.session.id.clone());
        let known = self.shared.drafts().newest(&id);
        self.detail_task = cx.spawn_in(window, async move |this, cx| {
            let detail = cx.background_spawn(async move { backend.detail(&id) }).await;
            let _ = this.update_in(cx, |this, window, cx| match detail {
                Ok(detail) => {
                    let agent = this.session.agent;
                    let account = &this.session.account;
                    let own = |left: &&Allowance| Some(left.agent) == agent && left.account == *account;
                    let left = detail.left.iter().find(own).cloned();
                    this.composer.update(cx, |c, _| (c.usage, c.left) = (detail.usage.clone(), left));
                    this.composer
                        .update(cx, |c, cx| c.show_queue(detail.queue.clone(), known, &detail.today, window, cx));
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

    /// Only while the conversation is on the screen.
    pub fn step_question(&mut self, step: isize, window: &Window, cx: &mut Context<Self>) {
        if !self.changes_seen(window) || !(self.whole || self.narrow(window)) {
            self.marks.update(cx, |m, cx| m.step(step, cx));
        }
    }

    /// There is room for the conversation or for the changes, not for both.
    fn narrow(&self, window: &Window) -> bool {
        self.page_width(window) < theme::NARROW
    }

    fn page_width(&self, window: &Window) -> Pixels {
        window.viewport_size().width - if folded(&self.shared, window) { px(0.) } else { self.shared.sidebar() }
    }

    fn conversation(&self, window: &Window, cx: &App) -> Div {
        self.composer
            .read(cx)
            .takes_files(v_flex())
            .relative()
            .size_full()
            // Text scrolls away below the header, so a line shows where.
            .border_t_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_h_0().child(still(&self.transcript, window)))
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
        if seen && self.unread {
            // The window became wide enough for them.
            cx.on_next_frame(window, |this, window, cx| this.show_changes(window, cx));
        }
        if !seen
            && [
                self.changes.focus_handle(cx),
                self.commits.focus_handle(cx),
                self.files.focus_handle(cx),
                self.agents.focus_handle(cx),
            ]
            .into_iter()
            .chain(self.terminals.as_ref().map(|(terminals, _)| terminals.focus_handle(cx)))
            .any(|handle| handle.is_focused(window))
        {
            // The window became too narrow for the panel. Without a focus on the page no key would work.
            cx.on_next_frame(window, |this, window, cx| this.focus(window, cx));
        }
        let header = self.header(window, cx);
        let page = v_flex().id("session-view").track_focus(&self.focus).size_full().child(self.rich.card.clone());
        if !seen || narrow || self.whole {
            let body = if seen { self.side(window, cx) } else { self.conversation(window, cx) };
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
