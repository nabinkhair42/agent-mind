//! The page of one session: the conversation and its changes.

use super::composer::{Composer, Sent};
use super::marks::Marks;
use super::transcript::{OpenFile, Transcript};
use super::{Shared, ToggleChanges, folded, header, secret, still};
use crate::changes_view::{self, Arranged, Changes, Place, Source};
use crate::theme;
use agentmind_desktop::app::{Detail, shown_path};
use agentmind_desktop::graph::{Commit, Session, State};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, IconName, TitleBar, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Changes,
    Commits,
}

pub struct SessionView {
    shared: Shared,
    session: Arc<Session>,
    detail: Option<Detail>,
    /// The changes were not asked for, because nobody could see them.
    unread: bool,
    detail_task: Task<()>,
    transcript: Entity<Transcript>,
    marks: Entity<Marks>,
    composer: Entity<Composer>,
    changes: Entity<Changes>,
    panes: Entity<ResizableState>,
    /// In a narrow window: the changes are shown and not the conversation.
    on_changes: bool,
    tab: Tab,
    focus: FocusHandle,
    _watch: Vec<Subscription>,
}

impl SessionView {
    pub fn new(shared: Shared, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let transcript = cx.new(|cx| Transcript::new(shared.clone(), cx));
        let marks = cx.new(|cx| Marks::new(shared.clone(), transcript.clone(), cx));
        let composer = cx.new(|cx| Composer::new(shared.clone(), window, cx));
        let changes = cx.new(|cx| Changes::new(shared.backend.clone(), shared.layout.get(), window, cx));
        let watch = vec![
            cx.subscribe_in(&composer, window, |this, _, _: &Sent, window, cx| this.read(window, cx)),
            cx.subscribe(&changes, |this, _, arranged: &Arranged, cx| {
                this.shared.keep_layout(
                    |layout| (layout.files_height, layout.side_by_side) = (arranged.files_height, arranged.side_by_side),
                    cx,
                )
            }),
            cx.subscribe_in(&transcript, window, |this, _, OpenFile(path): &OpenFile, window, cx| {
                if !this.changes_seen(window) {
                    this.toggle_changes(window, cx);
                }
                this.tab = Tab::Changes;
                this.changes.update(cx, |changes, cx| changes.show_file(path.clone(), window, cx));
                cx.notify();
            }),
            // The tab says how many there are.
            cx.observe(&changes, |_, _, cx| cx.notify()),
        ];
        Self {
            shared,
            session,
            detail: None,
            unread: false,
            detail_task: Task::ready(()),
            transcript,
            marks,
            composer,
            changes,
            panes: cx.new(|_| ResizableState::default()),
            on_changes: false,
            tab: Tab::Changes,
            focus: cx.focus_handle(),
            _watch: watch,
        }
    }

    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub fn open(&mut self, session: Arc<Session>, message: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.session = session.clone();
        (self.detail, self.tab) = (None, Tab::Changes);
        let agent = words::speaker(session.agent);
        self.transcript.update(cx, |t, cx| t.open(session.id.clone(), agent, message, cx));
        self.marks.update(cx, |m, cx| m.open(session.id.clone(), cx));
        self.composer.update(cx, |c, cx| c.show(session, window, cx));
        self.read(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// The cursor goes to the follow-up box when it takes text, so typing works at once.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let composer = self.composer.read(cx);
        if composer.open() && !self.on_changes { self.composer.clone().update(cx, |c, cx| c.focus(window, cx)) } else { self.focus.focus(window, cx) }
    }

    /// Something changed on this computer. Only what belongs to this session is read again.
    pub fn update(&mut self, sessions: &[Arc<Session>], window: &mut Window, cx: &mut Context<Self>) {
        if let Some(now) = sessions.iter().find(|s| s.id == self.session.id).filter(|s| **s != self.session).cloned() {
            let spoke = now.at != self.session.at || now.latest != self.session.latest;
            self.session = now.clone();
            self.composer.update(cx, |c, cx| c.show(now, window, cx));
            if spoke {
                self.transcript.update(cx, |t, cx| t.refresh(cx));
                self.marks.update(cx, |m, cx| m.refresh(cx));
            }
            self.read(window, cx);
        } else {
            self.composer.update(cx, |c, cx| c.check(window, cx));
        }
        cx.notify();
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), self.session.id.clone());
        self.detail_task = cx.spawn_in(window, async move |this, cx| {
            let detail = cx.background_spawn(async move { backend.detail(&id) }).await;
            let _ = this.update_in(cx, |this, window, cx| match detail {
                Ok(detail) => {
                    this.composer.update(cx, |c, cx| c.show_queue(detail.queue.clone(), window, cx));
                    this.detail = Some(detail);
                    this.show_changes(window, cx);
                }
                Err(e) => eprintln!("agentmind: could not read the session: {e}"),
            });
        });
    }

    /// Git is only asked while somebody looks at the answer.
    pub fn show_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unread = !self.changes_seen(window);
        let Some(detail) = self.detail.as_ref().filter(|_| !self.unread) else { return };
        let place = match self.session.state {
            State::Elsewhere => Place::Elsewhere(words::computer(&self.session).unwrap_or("the computer it ran on").into()),
            _ => Place::Here,
        };
        let source = Source { session: self.session.id.clone(), place, commits: detail.commits.clone() };
        self.changes.update(cx, |changes, cx| changes.show(source, window, cx));
    }

    pub fn step_question(&mut self, step: isize, cx: &mut Context<Self>) {
        self.marks.update(cx, |m, cx| m.step(step, cx));
    }

    pub fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.narrow(window) {
            self.on_changes ^= true;
            self.focus(window, cx);
        } else {
            self.shared.keep_layout(|layout| layout.panel_open ^= true, cx);
        }
        self.show_changes(window, cx);
        cx.notify();
    }

    /// There is room for the conversation or for the changes, not for both.
    fn narrow(&self, window: &Window) -> bool {
        let sidebar = if folded(&self.shared, window) { px(0.) } else { theme::SIDEBAR };
        window.viewport_size().width - sidebar < theme::NARROW
    }

    fn changes_seen(&self, window: &Window) -> bool {
        if self.narrow(window) { self.on_changes } else { self.shared.layout.get().panel_open }
    }

    /// Shows or hides the changes. It is in the row of tabs, and in the header while there are no tabs.
    fn toggle(&self, window: &Window, cx: &mut Context<Self>) -> Button {
        let words = match (self.narrow(window), self.changes_seen(window)) {
            (true, true) => "Show the conversation",
            (_, false) => "Show the changes",
            (false, true) => "Hide the changes",
        };
        Button::new("toggle-changes")
            .ghost()
            .icon(IconName::PanelRight)
            .accessibility_label(words)
            .tooltip_with_action(words, &ToggleChanges, Some("Shell"))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_changes(window, cx)))
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let session = &self.session;
        let title = SharedString::from(session.title.clone());
        let content = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(10.))
            .text_size(theme::SMALL)
            .child(
                div()
                    .id("open-title")
                    .min_w_0()
                    .text_size(theme::READING)
                    .font_weight(FontWeight::MEDIUM)
                    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                    .child(secret::line("title", &session.title, cx)),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .bg(cx.theme().muted)
                    .text_color(cx.theme().muted_foreground)
                    .child(words::state(session)),
            )
            .child(div().flex_1())
            .children((!self.changes_seen(window)).then(|| self.toggle(window, cx)));
        header(content, &self.shared, window, cx).into_any_element()
    }

    fn commits(&self) -> &[Commit] {
        self.detail.as_ref().map_or(&[], |detail| &detail.commits)
    }

    /// The changes and the commits, each behind a tab.
    fn side(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let tab = |tab: Tab, name: &'static str, count: usize, cx: &mut Context<Self>| {
            let (here, theme) = (self.tab == tab, cx.theme());
            let quiet = theme.muted_foreground;
            Button::new(name)
                .ghost()
                .h(theme::TAB)
                .px(px(10.))
                .rounded(theme::RADIUS)
                .role(Role::Tab)
                .aria_selected(here)
                .accessibility_label(if count > 0 { format!("{name}, {count}") } else { name.into() })
                .when(here, |b| b.bg(theme.sidebar_accent))
                .child(
                    h_flex()
                        .gap(px(6.))
                        .text_size(theme::BODY)
                        .child(div().when(!here, |d| d.text_color(quiet)).child(name))
                        .when(count > 0, |d| d.child(div().text_color(quiet).font_features(theme::numbers()).child(count.to_string()))),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }))
        };
        let tabs = h_flex()
            .id("tabs")
            .role(Role::TabList)
            .aria_label("Changes and commits")
            .gap(theme::TIGHT)
            .child(tab(Tab::Changes, "Changes", self.changes.read(cx).count(), cx))
            .child(tab(Tab::Commits, "Commits", self.commits().len(), cx));
        let row = h_flex().flex_1().min_w_0().pr(theme::NEAR).child(tabs).child(div().flex_1()).child(self.toggle(window, cx));
        let canvas = cx.theme().title_bar;
        let bar = TitleBar::new().window_controls(false).h(theme::HEADER).pl(px(10.)).bg(canvas).border_b_0();
        let body = match self.tab {
            Tab::Changes => still(&self.changes, window),
            Tab::Commits => self.commit_list(cx),
        };
        v_flex()
            .size_full()
            .bg(canvas)
            .child(div().id("side-header").flex_none().w_full().child(bar.child(row)))
            .child(div().flex_1().min_h_0().border_t_1().border_color(cx.theme().border).child(body))
    }

    fn commit_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.commits().is_empty() {
            let known = self.detail.is_some();
            return div().size_full().when(known, |d| d.child(changes_view::note(Some("No commits"), "This session has not committed anything.", cx))).into_any_element();
        }
        let row = |this: &Self, ix: usize, cx: &mut Context<Self>| {
            let commit = this.commits().get(ix)?;
            let (hash, message) = (commit.hash.clone(), shown_path(commit.message.lines().next().unwrap_or_default()));
            let short = div().flex_none().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).font_family(cx.theme().mono_font_family.clone());
            let row = Button::new(("commit", ix))
                .ghost()
                .w_full()
                .h(theme::FILE_ROW)
                .px(px(10.))
                .rounded(theme::ROW_RADIUS)
                .accessibility_label(format!("{message}, {hash}"))
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .gap(theme::CLOSE)
                        .text_size(theme::BODY)
                        .child(div().flex_1().min_w_0().child(secret::line("commit", &message, cx)))
                        .child(short.child(hash.clone())),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tab = Tab::Changes;
                    this.changes.update(cx, |changes, cx| changes.show_commit(&hash, window, cx));
                    cx.notify();
                }));
            Some(div().w_full().px(theme::ROW_SIDE).child(row))
        };
        uniform_list(
            "commits",
            self.commits().len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| range.filter_map(|ix| row(this, ix, cx)).collect::<Vec<_>>()),
        )
        .size_full()
        .py(theme::ROW_SIDE)
        .into_any_element()
    }

    fn conversation(&self, window: &Window, cx: &App) -> Div {
        v_flex()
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
        let (layout, narrow, seen) = (self.shared.layout.get(), self.narrow(window), self.changes_seen(window));
        if seen && self.unread {
            // The window became wide enough for them.
            cx.on_next_frame(window, |this, window, cx| this.show_changes(window, cx));
        }
        let header = self.header(window, cx);
        let page = v_flex().id("session-view").track_focus(&self.focus).size_full();
        if !seen || narrow {
            let body = if seen { self.side(window, cx) } else { self.conversation(window, cx) };
            return page.child(header).child(div().flex_1().min_h_0().child(body));
        }
        let side = self.side(window, cx);
        // On a Mac the changes reach the top of the window. Elsewhere the window's buttons are there.
        let (above, inside) = if cfg!(target_os = "macos") { (None, Some(header)) } else { (Some(header), None) };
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
