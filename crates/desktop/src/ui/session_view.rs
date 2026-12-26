//! The page of one session: the conversation and its changes.

use super::agents::Agents;
use super::commits::Commits;
use super::composer::{Composer, Did};
use super::files::{ShowChanged, ShowFile};
use super::icons::{self, mark};
use super::in_context::InContext;
use super::links::Rich;
use super::marks::Marks;
use super::parts::{self, Tone};
use super::popup::Opens;
use super::session_menu::{self, Asked};
use super::transcript::{Edited, OpenFile, Transcript};
use super::{OpenSession, Shared, ToggleChanges, folded, header, header_side, in_bar, now, secret, still, window_buttons};
use crate::changes_view::{Arranged, Changes, Place, ShowCommits, Source, Unchanged, note};
use crate::files_view::FilesView;
use crate::theme;
use agentmind_desktop::files::Root;
use agentmind_desktop::app::{Detail, Link};
use agentmind_desktop::graph::{Hit, Session, State};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Changes,
    Commits,
    Files,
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
    /// The person asked for it in this session, so it has a tab.
    with_context: bool,
    panes: Entity<ResizableState>,
    /// In a narrow window: the changes are shown and not the conversation.
    on_changes: bool,
    /// The person gave the panel the whole width.
    whole: bool,
    tab: Tab,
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
        let [changes, of_commit] = [(); 2].map(|_| cx.new(|cx| Changes::new(shared.backend.clone(), shared.layout.get(), window, cx)));
        let commits = cx.new(|cx| Commits::new(of_commit.clone(), cx));
        let of_agent = cx.new(|cx| Transcript::new(shared.clone(), rich.clone(), ListAlignment::Top, cx));
        let agents = cx.new(|cx| Agents::new(shared.clone(), of_agent.clone(), cx));
        let files = cx.new(|cx| FilesView::new(shared.clone(), transcript.clone(), window, cx));
        let in_context = cx.new(|_| InContext::new(shared.clone()));
        let of_file = files.read(cx).rich.files.clone();
        let keep = |this: &mut Self, _: Entity<Changes>, arranged: &Arranged, cx: &mut Context<Self>| {
            this.shared.keep_layout(|layout| (layout.side_by_side, layout.wrap, layout.file_list) = (arranged.side_by_side, arranged.wrap, arranged.file_list), cx)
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
            cx.subscribe_in(&transcript, window, |this, _, OpenFile(path), window, cx| this.show_file(path, None, window, cx)),
            cx.subscribe(&transcript, |_, _, open: &OpenSession, cx| cx.emit(open.clone())),
            cx.subscribe(&transcript, |_, _, asked: &Asked, cx| cx.emit(asked.clone())),
            cx.subscribe_in(&transcript, window, |this, _, _: &Edited, window, cx| this.focus(window, cx)),
            cx.subscribe_in(&of_agent, window, |this, _, OpenFile(path), window, cx| this.show_file(path, None, window, cx)),
            cx.subscribe_in(&rich.files, window, |this, _, ShowChanged(path, line), window, cx| this.show_file(path, *line, window, cx)),
            cx.subscribe_in(&rich.files, window, |this, _, file: &ShowFile, window, cx| this.read_file(file, window, cx)),
            cx.subscribe_in(&of_file, window, |this, _, file: &ShowFile, window, cx| this.read_file(file, window, cx)),
            // Files can change without the session saying so, for example in the person's editor.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.unread = true;
                    cx.notify();
                }
            }),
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
            with_context: false,
            panes: cx.new(|_| ResizableState::default()),
            on_changes: false,
            whole: false,
            tab: Tab::Changes,
            focus: cx.focus_handle(),
            _watch: watch,
        }
    }

    fn show_file(&mut self, path: &str, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.tab = Tab::Changes;
        self.changes.update(cx, |changes, cx| changes.show_file(path.into(), line, window, cx));
        cx.notify();
    }

    /// A file below the folder that the session did not change.
    fn read_file(&mut self, ShowFile { path, line }: &ShowFile, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = Tab::Files;
        self.files.update(cx, |files, cx| files.open(path.clone(), *line, window, cx));
        if self.changes_seen(window) { self.show_changes(window, cx) } else { self.toggle_changes(window, cx) }
        cx.notify();
    }

    fn show_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = self.wanted.take() else { return };
        let name = hit.text.replace(['\u{2}', '\u{3}'], "");
        if hit.kind == "file" {
            return self.show_file(&name, None, window, cx);
        }
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.tab = Tab::Commits;
        self.commits.update(cx, |commits, cx| commits.open_named(&name, window, cx));
        cx.notify();
    }

    fn show_commits(&mut self, _: &Entity<Changes>, _: &ShowCommits, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = Tab::Commits;
        self.commits.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn show_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.tab, self.with_context) = (Tab::Context, true);
        if self.changes_seen(window) { self.show_changes(window, cx) } else { self.toggle_changes(window, cx) }
        cx.notify();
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
        (self.detail, self.tab, self.whole, self.with_context) = (None, Tab::Changes, false, false);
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
        if composer.open() && !self.on_changes && !self.whole { self.composer.clone().update(cx, |c, cx| c.focus(window, cx)) } else { self.focus.focus(window, cx) }
    }

    /// Puts each message of the person where it stands now: on the tray, or below the conversation.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let (asked, turn) = (self.transcript.read(cx).asked(), self.transcript.read(cx).turn());
        let permission = self.transcript.read(cx).permission();
        self.composer.update(cx, |c, cx| {
            c.works(turn, cx);
            c.asks(permission, cx);
        });
        let pending = self.composer.update(cx, |c, cx| c.arrange(asked.as_deref(), cx));
        let working = self.shared.busy.borrow().line(&self.session, now());
        // The agent has it, so its record shows it soon.
        let taken = pending.iter().any(|p| p.says.is_empty());
        let lively = !pending.is_empty() || working.is_some();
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
            if !matches!(self.session.state, State::Finished | State::Elsewhere) {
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
                    let left = detail.left.iter().find(|left| Some(left.agent) == agent).cloned();
                    this.composer.update(cx, |c, _| (c.usage, c.left) = (detail.usage.clone(), left));
                    this.composer.update(cx, |c, cx| c.show_queue(detail.queue.clone(), known, &detail.today, window, cx));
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

    /// Git is only asked while somebody looks at the answer.
    pub fn show_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unread = !self.changes_seen(window);
        if self.tab == Tab::Files && !self.unread {
            self.files.update(cx, |files, cx| files.refresh(window, cx));
        }
        if self.tab == Tab::Context && !self.unread {
            self.in_context.update(cx, |page, cx| page.show(&self.session, cx));
        }
        let Some(detail) = self.detail.as_ref().filter(|_| !self.unread) else { return };
        let place = match self.session.state {
            State::Elsewhere => {
                let (backend, name) = (&self.shared.backend, words::computer(&self.session).unwrap_or("The other device"));
                let id = detail.computer.clone().unwrap_or_default();
                let link = backend.link(&id);
                let why = match link.problem(name) {
                    Some(why) => why,
                    None if backend.computers().iter().any(|computer| computer.id == id) => format!("Connecting to {name}."),
                    None => format!("{name} is no longer in the team."),
                };
                Place::Elsewhere { why, reconnect: (link == Link::Disconnected).then_some(id) }
            }
            _ => Place::Here,
        };
        let (session, list, today) = (self.session.id.clone(), detail.commits.clone(), detail.today.clone());
        let (edited, committed) = (detail.files.clone(), !list.is_empty());
        self.commits.update(cx, |commits, cx| commits.show(session.clone(), place.clone(), list, today, cx));
        self.changes.update(cx, |changes, cx| {
            changes.remember(&edited, committed, cx);
            changes.show(Source { session, place, commit: None }, window, cx);
        });
    }

    /// Only while the conversation is on the screen.
    pub fn step_question(&mut self, step: isize, window: &Window, cx: &mut Context<Self>) {
        if !self.changes_seen(window) || !(self.whole || self.narrow(window)) {
            self.marks.update(cx, |m, cx| m.step(step, cx));
        }
    }

    pub fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.narrow(window) {
            self.on_changes ^= true;
            self.focus(window, cx);
        } else {
            self.shared.keep_layout(|layout| layout.panel_open ^= true, cx);
            self.whole = false;
            if !self.changes_seen(window) {
                // The focus may have been in the panel.
                self.focus(window, cx);
            }
        }
        self.show_changes(window, cx);
        cx.notify();
    }

    /// There is room for the conversation or for the changes, not for both.
    fn narrow(&self, window: &Window) -> bool {
        self.page_width(window) < theme::NARROW
    }

    fn page_width(&self, window: &Window) -> Pixels {
        window.viewport_size().width - if folded(&self.shared, window) { px(0.) } else { theme::SIDEBAR }
    }

    /// The state beside the title. Where the title needs the room, only the agent's icon, and the words under the pointer.
    fn state(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        // What an earlier session asks can only be answered on its own page.
        let earlier = self.session.earlier_one();
        let show = earlier.clone().map(|earlier| parts::small(parts::quiet("show-earlier", words::earlier(&earlier))).on_click(cx.listener(move |this, _, window, cx| this.open(earlier.clone(), None, window, cx))));
        let (session, theme) = (earlier.as_ref().unwrap_or(&self.session), cx.theme());
        let beside = self.changes_seen(window) && !self.narrow(window) && !self.whole && !buttons_at_right(window, cx);
        let changes = px(if beside { self.shared.layout.get().changes_width } else { 0. });
        let room = (self.page_width(window) - changes).max(theme::SMALLEST_CONVERSATION) - header_side(&self.shared, window, cx) - theme::NEAR;
        let (tone, beside) = (Tone::of(session), h_flex().flex_none().gap(theme::CLOSE).text_color(theme.muted_foreground));
        if room >= theme::WITH_STATE {
            return beside.child(mark(session.agent, cx)).child(parts::badge(tone, words::state(session), cx)).children(show).into_any_element();
        }
        let words = SharedString::from(format!("{} · {}", words::agent(session.agent).unwrap_or("Unknown agent"), words::state(session)));
        let beside = beside.h(theme::SMALL_BUTTON).id("state").role(Role::Image).aria_label(words.clone()).child(icons::agent(session.agent).with_size(theme::MARK));
        h_flex().flex_none().child(beside.child(parts::sign(tone, cx)).tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))).children(show).into_any_element()
    }

    /// The branch of a worktree, whose name is cut before the title.
    fn worktree(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let branch = self.session.worktree.as_ref()?.branch.clone().map(SharedString::from);
        let name = div().min_w_0().max_w(theme::BRANCH).truncate().text_color(cx.theme().muted_foreground);
        Some(h_flex().min_w_0().flex_shrink(8.).gap(px(6.)).children(icons::worktree(&self.session, cx)).children(branch.map(|branch| name.child(branch))))
    }

    pub fn changes_seen(&self, window: &Window) -> bool {
        if self.narrow(window) { self.on_changes } else { self.shared.layout.get().panel_open }
    }

    /// Shows or hides the changes. It is in the row of tabs, and in the header while there are no tabs.
    fn toggle(&self, window: &Window, cx: &mut Context<Self>) -> Button {
        let words = match (self.narrow(window), self.changes_seen(window)) {
            (true, true) => "Show the conversation",
            (_, false) => "Show the changes",
            (false, true) => "Hide the changes",
        };
        parts::icon("toggle-changes", IconName::PanelRight, words)
            .tooltip_with_action(words, &ToggleChanges, Some("Shell"))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_changes(window, cx)))
    }

    /// Gives the panel the whole width, and back.
    fn widen(&self, cx: &mut Context<Self>) -> Button {
        let (icon, words) = if self.whole { (IconName::Minimize, "Show the conversation too") } else { (IconName::Maximize, "Use the whole width") };
        parts::icon("widen", icon, words).flex_none().on_click(cx.listener(|this, _, window, cx| {
            this.whole ^= true;
            // The prompt box may have the focus, and out of sight it would swallow every key.
            this.focus(window, cx);
            cx.notify();
        }))
    }

    /// Only the panel is there, and there is room for its tabs beside the title.
    fn in_one_row(&self, window: &Window) -> bool {
        self.whole && self.changes_seen(window) && !self.narrow(window)
    }

    /// The title, which opens the menu of the session.
    fn title(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (view, session, shared) = (cx.entity(), self.session.clone(), self.shared.clone());
        let title = SharedString::from(session.title.clone());
        let gap = px(6.);
        let name = h_flex()
            .w_full()
            .min_w_0()
            .gap(gap)
            .text_size(theme::READING)
            .font_weight(FontWeight::MEDIUM)
            .child(div().flex_1().min_w_0().child(secret::line("title", &title, cx)))
            .child(Icon::new(IconName::ChevronDown).with_size(theme::MARK).flex_none().text_color(cx.theme().muted_foreground));
        let button = Button::new("open-title")
            .h(theme::SEND)
            .w_full()
            .min_w_0()
            .px(theme::NEAR)
            .border_0()
            .bg(cx.theme().sidebar_accent)
            .rounded(theme::ROW_RADIUS)
            .accessibility_label(format!("{title}, session menu"))
            .child(name);
        // shortcut: a short title that only a very narrow window cuts has no tooltip, measure the real room if people miss it.
        let run = TextRun {
            len: title.len(),
            font: Font { weight: FontWeight::MEDIUM, ..font(cx.theme().font_family.clone()) },
            color: cx.theme().foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let one_line = SharedString::from(title.replace('\n', " "));
        let whole = window.text_system().shape_line(one_line, theme::READING, &[run], None).width().ceil() + theme::NEAR * 2. + gap + theme::MARK;
        let cut = whole > theme::TITLE;
        let menu = div().id("title-menu").occlude().w(whole.min(theme::TITLE)).min_w_0().when(cut, |d| {
            d.tooltip(move |window, cx| {
                // Over the open menu it would hide the first rows.
                if super::in_menu(window) {
                    return cx.new(|_| EmptyView).into();
                }
                Tooltip::new(title.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx)
            })
        });
        let rows = move |view: &Entity<Self>, cx: &mut App| session_menu::rows(view, &session, &shared, cx);
        menu.child(Opens::new("title", "Session", &view, rows, button).wide(theme::TITLE, theme::TITLE))
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let content = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(10.))
            .text_size(theme::SMALL)
            .child(self.title(window, cx))
            .child(self.state(window, cx))
            .children(self.worktree(cx))
            .when(!self.changes_seen(window), |d| d.child(div().flex_1()).child(in_bar(self.toggle(window, cx))))
            // The title is cut before the tabs are.
            .when(self.in_one_row(window), |d| d.child(self.tabs(window, cx).pl(theme::CLOSE).flex_grow(1.).flex_shrink_0()));
        header(content, &self.shared, window, cx).into_any_element()
    }

    /// The tabs of the panel, and at the end the buttons that widen and close it.
    fn tabs(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (files, agents) = (self.files.read(cx).here(), self.agents.read(cx).count());
        let count = 2 + [files, agents.is_some(), self.with_context].into_iter().filter(|there| *there).count();
        let page = self.page_width(window);
        let width = if self.narrow(window) || self.whole { page } else { px(self.shared.layout.get().changes_width).min(page - theme::SMALLEST_CONVERSATION) };
        // Without the room for every name, only the open tab has one.
        let tight = width < theme::NAMED_TAB * count as f32 + theme::TOGGLE * 2.;
        let tab = |tab: Tab, name: &'static str, icon: assets::IconName, count: usize, cx: &mut Context<Self>| {
            let (here, theme) = (self.tab == tab, cx.theme());
            let quiet = theme.muted_foreground;
            let button = Button::new(name)
                .ghost()
                .h(theme::TAB)
                .px(px(10.))
                .rounded(theme::RADIUS)
                .role(Role::Tab)
                .aria_selected(here)
                .accessibility_label(if count > 0 { format!("{name}, {}", words::number(count)) } else { name.into() })
                .when(here, |b| b.bg(theme.sidebar_accent))
                .when(tight && !here, |b| b.tooltip(name))
                .child(
                    h_flex()
                        .gap(px(6.))
                        .text_size(theme::BODY)
                        .child(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet))
                        .when(here || !tight, |d| d.child(div().when(!here, |d| d.text_color(quiet)).child(name)))
                        .when(count > 0, |d| d.child(div().text_color(quiet).font_features(theme::numbers()).child(words::number(count)))),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.tab == tab {
                        // A second click leaves the commit or the agent that is open.
                        match tab {
                            Tab::Commits => this.commits.update(cx, |commits, cx| commits.close(window, cx)),
                            Tab::Files => this.files.update(cx, |files, cx| files.browse(window, cx)),
                            Tab::Agents => this.agents.update(cx, |agents, cx| agents.close(window, cx)),
                            Tab::Changes | Tab::Context => {}
                        }
                    }
                    if std::mem::replace(&mut this.tab, tab) != tab && matches!(tab, Tab::Files | Tab::Context) {
                        this.show_changes(window, cx);
                    }
                    // The arrow keys work in a list at once.
                    match tab {
                        Tab::Commits => this.commits.focus_handle(cx).focus(window, cx),
                        Tab::Files => this.files.focus_handle(cx).focus(window, cx),
                        Tab::Agents => this.agents.focus_handle(cx).focus(window, cx),
                        Tab::Changes | Tab::Context => {}
                    }
                    cx.notify();
                }));
            in_bar(button)
        };
        let tabs = h_flex()
            .id("tabs")
            .role(Role::TabList)
            .aria_label("Changes, commits, files, agents and context")
            .gap(theme::TIGHT)
            .child(tab(Tab::Changes, "Changes", assets::IconName::FileDiff, self.changes.read(cx).count(), cx))
            .child(tab(Tab::Commits, "Commits", assets::IconName::GitCommitHorizontal, self.commits.read(cx).count(), cx))
            .children(files.then(|| tab(Tab::Files, "Files", assets::IconName::Folder, 0, cx)))
            // Only for a session that has any, or may have some while older ones are still read.
            .children(agents.map(|count| tab(Tab::Agents, "Agents", assets::IconName::Bot, count, cx)))
            .children(self.with_context.then(|| tab(Tab::Context, "Context", assets::IconName::Gauge, 0, cx)));
        h_flex()
            .gap(theme::TIGHT)
            // The space around the tabs is for the focus ring.
            .child(tabs.flex_1().min_w_0().ml(-theme::TIGHT).p(theme::TIGHT).overflow_hidden())
            .children((!self.narrow(window)).then(|| in_bar(self.widen(cx))))
            .child(in_bar(self.toggle(window, cx)))
    }

    /// The changes, the commits, the files and the agents, each behind a tab.
    fn side(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let canvas = cx.theme().title_bar;
        let bar = (!self.in_one_row(window)).then(|| {
            // The kit's title bar grows with its content. Taken out of its sizes, the tabs are cut and the buttons always stay.
            let row = div().relative().flex_1().h_full().child(self.tabs(window, cx).absolute().inset_0().pr(theme::NEAR));
            TitleBar::new().window_controls(false).h(theme::HEADER).pl(px(10.)).bg(canvas).border_b_0().child(row)
        });
        let body = match (self.tab, &self.failed) {
            (Tab::Changes | Tab::Commits, Some(why)) if self.detail.is_none() => {
                let retry = parts::normal("retry", "Try again").icon(assets::IconName::RefreshCw).on_click(cx.listener(|this, _, window, cx| this.read(window, cx)));
                note(Some("The session cannot be read"), why.clone(), cx).child(retry.mt(theme::CLOSE)).into_any_element()
            }
            (Tab::Changes, _) => still(&self.changes, window),
            (Tab::Commits, _) => still(&self.commits, window),
            (Tab::Files, _) => still(&self.files, window),
            (Tab::Agents, _) => still(&self.agents, window),
            (Tab::Context, _) => self.in_context.clone().into_any_element(),
        };
        // The page header ends with a line here too, where it goes over the panel.
        let below = bar.is_some() && (self.narrow(window) || buttons_at_right(window, cx));
        v_flex()
            .size_full()
            .bg(canvas)
            .when(below, |d| d.border_t_1().border_color(cx.theme().border))
            .children(bar.map(|bar| div().id("side-header").flex_none().w_full().child(bar)))
            .child(div().flex_1().min_h_0().border_t_1().border_color(cx.theme().border).child(body))
    }

    fn conversation(&self, window: &Window, cx: &App) -> Div {
        self.composer.read(cx).takes_files(v_flex())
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

/// Always on Windows, and on Linux when the app draws them there. The page header then goes over the panel too.
fn buttons_at_right(window: &Window, cx: &App) -> bool {
    cfg!(windows) || !window_buttons(window, cx)[1].is_empty()
}

impl Focusable for SessionView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SessionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (layout, narrow, seen) = (self.shared.layout.get(), self.narrow(window), self.changes_seen(window));
        if seen && self.unread {
            // The window became wide enough for them.
            cx.on_next_frame(window, |this, window, cx| this.show_changes(window, cx));
        }
        if !seen && [self.changes.focus_handle(cx), self.commits.focus_handle(cx), self.files.focus_handle(cx), self.agents.focus_handle(cx)].iter().any(|handle| handle.is_focused(window)) {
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
        let shared = self.shared.clone();
        page.children(above).child(
            div().flex_1().min_h_0().child(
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
                            v_flex().size_full().children(inside).child(div().flex_1().min_h_0().child(self.conversation(window, cx))),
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
