//! The page of one session: the conversation and its changes.

use super::composer::{Composer, Sent};
use super::transcript::Transcript;
use super::{Shared, ToggleChanges, folded, header, secret, still};
use crate::changes_view::{Arranged, Changes, Place, Source};
use crate::theme;
use agentmind_desktop::app::Detail;
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, IconName, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::*;
use std::sync::Arc;

pub struct SessionView {
    shared: Shared,
    session: Arc<Session>,
    detail: Option<Detail>,
    /// The changes were not asked for, because nobody could see them.
    unread: bool,
    detail_task: Task<()>,
    transcript: Entity<Transcript>,
    composer: Entity<Composer>,
    changes: Entity<Changes>,
    panes: Entity<ResizableState>,
    /// In a narrow window: the changes are shown and not the conversation.
    on_changes: bool,
    /// The changes take the whole width.
    expanded: bool,
    focus: FocusHandle,
    _watch: Vec<Subscription>,
}

impl SessionView {
    pub fn new(shared: Shared, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let transcript = cx.new(|cx| Transcript::new(shared.clone(), cx));
        let composer = cx.new(|cx| Composer::new(shared.clone(), window, cx));
        let changes = cx.new(|cx| Changes::new(shared.layout.get(), window, cx));
        let watch = vec![
            cx.subscribe_in(&composer, window, |this, _, _: &Sent, window, cx| this.read(window, cx)),
            cx.subscribe(&changes, |this, _, arranged: &Arranged, cx| {
                this.shared.keep_layout(
                    |layout| (layout.files_height, layout.side_by_side) = (arranged.files_height, arranged.side_by_side),
                    cx,
                )
            }),
        ];
        Self {
            shared,
            session,
            detail: None,
            unread: false,
            detail_task: Task::ready(()),
            transcript,
            composer,
            changes,
            panes: cx.new(|_| ResizableState::default()),
            on_changes: false,
            expanded: false,
            focus: cx.focus_handle(),
            _watch: watch,
        }
    }

    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub fn open(&mut self, session: Arc<Session>, message: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.session = session.clone();
        self.detail = None;
        let agent = words::speaker(session.agent);
        self.transcript.update(cx, |t, cx| t.open(session.id.clone(), agent, message, cx));
        self.composer.update(cx, |c, cx| c.show(session, window, cx));
        self.read(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// The cursor goes to the follow-up box when it takes text, so typing works at once.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let composer = self.composer.read(cx);
        if composer.open() && !self.on_changes && !self.expanded { self.composer.clone().update(cx, |c, cx| c.focus(window, cx)) } else { self.focus.focus(window, cx) }
    }

    /// Something changed on this computer. Only what belongs to this session is read again.
    pub fn update(&mut self, sessions: &[Arc<Session>], window: &mut Window, cx: &mut Context<Self>) {
        if let Some(now) = sessions.iter().find(|s| s.id == self.session.id).filter(|s| **s != self.session).cloned() {
            let spoke = now.at != self.session.at || now.latest != self.session.latest;
            self.session = now.clone();
            self.composer.update(cx, |c, cx| c.show(now, window, cx));
            if spoke {
                self.transcript.update(cx, |t, cx| t.refresh(cx));
            }
            self.read(window, cx);
        }
        cx.notify();
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), self.session.id.clone());
        self.detail_task = cx.spawn_in(window, async move |this, cx| {
            let detail = cx.background_spawn(async move { backend.detail(&id) }).await;
            let _ = this.update_in(cx, |this, window, cx| match detail {
                Ok(detail) => {
                    this.composer.update(cx, |c, cx| c.show_queue(detail.queue.clone(), cx));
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
        let place = match (&self.session.state, &self.session.folder) {
            (State::Elsewhere, _) => Place::Elsewhere("the computer it ran on".into()),
            (_, folder) => Place::Here(folder.clone().unwrap_or_default()),
        };
        let source = Source { session: self.session.id.clone(), place, commits: detail.commits.clone(), edited: detail.files.clone() };
        self.changes.update(cx, |changes, cx| changes.show(source, window, cx));
    }

    pub fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.narrow(window) {
            self.on_changes ^= true;
            self.focus(window, cx);
        } else if !std::mem::take(&mut self.expanded) {
            self.shared.keep_layout(|layout| layout.changes_shown ^= true, cx);
        }
        self.show_changes(window, cx);
        cx.notify();
    }

    /// There is room for the conversation or for the changes, not for both.
    fn narrow(&self, window: &Window) -> bool {
        let sidebar = if folded(&self.shared, window) { theme::STRIP } else { theme::SIDEBAR };
        window.viewport_size().width - sidebar < theme::NARROW
    }

    fn changes_seen(&self, window: &Window) -> bool {
        if self.narrow(window) { self.on_changes } else { self.expanded || self.shared.layout.get().changes_shown }
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (session, seen, narrow) = (&self.session, self.changes_seen(window), self.narrow(window));
        let title = SharedString::from(session.title.clone());
        let expand = (seen && !narrow).then(|| {
            let words = if self.expanded { "Show the conversation again" } else { "Show the changes in full width" };
            Button::new("expand")
                .ghost()
                .icon(if self.expanded { IconName::Minimize } else { IconName::Maximize })
                .accessibility_label(words)
                .tooltip(words)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.expanded ^= true;
                    this.show_changes(window, cx);
                    cx.notify();
                }))
        });
        let words = match (narrow, seen) {
            (true, true) => "Show the conversation",
            (_, false) => "Show the changes",
            (false, true) => "Hide the changes",
        };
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
                    .font_weight(FontWeight::SEMIBOLD)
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
                    .font_weight(FontWeight::MEDIUM)
                    .child(words::state(session)),
            )
            .child(div().flex_none().text_color(cx.theme().muted_foreground).child(words::project(&session.project).to_string()))
            .child(div().flex_1())
            .children(expand)
            .child(
                Button::new("changes")
                    .ghost()
                    .icon(IconName::PanelRight)
                    .accessibility_label(words)
                    .tooltip_with_action(words, &ToggleChanges, Some("Shell"))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_changes(window, cx))),
            );
        header(content, &self.shared, window, cx).into_any_element()
    }

    fn conversation(&self, window: &Window) -> Div {
        v_flex()
            .size_full()
            .child(div().flex_1().min_h_0().child(still(&self.transcript, window)))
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
        if !seen || narrow || self.expanded {
            let changes = || div().size_full().p(theme::CLOSE).child(still(&self.changes, window));
            return page.child(header).child(div().flex_1().min_h_0().child(if seen { changes() } else { self.conversation(window) }));
        }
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
                            v_flex().size_full().children(inside).child(div().flex_1().min_h_0().child(self.conversation(window))),
                        ),
                    )
                    .child(
                        resizable_panel()
                            .size(px(layout.changes_width))
                            .size_range(theme::SMALLEST_CONVERSATION..Pixels::MAX)
                            .child(div().size_full().p(theme::CLOSE).child(still(&self.changes, window))),
                    ),
            ),
        )
    }
}
