//! The row above a session: its title and the button of the side panel.

use super::{CloseTab, SessionView};
use crate::theme;
use crate::ui::icons;
use crate::ui::parts;
use crate::ui::popup::Opens;
use crate::ui::session_menu::{self};
use crate::ui::{OpenSession, ToggleChanges, WidenPanel, header, in_bar, secret};
use agentmind_desktop::graph::Session;
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

/// The button that closes the tab in front.
const CROSS: Pixels = px(18.);

impl SessionView {
    /// An earlier session of the chat that wants something: what it asks can only be answered on its own page. The state of
    /// this one stands in the sidebar and in the conversation.
    fn earlier(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let earlier = self.session.earlier_one()?;
        let show = parts::small(parts::quiet("show-earlier", words::earlier(&earlier)));
        Some(show.on_click(cx.listener(move |this, _, window, cx| this.open(earlier.clone(), None, window, cx))))
    }

    /// The branch of a worktree, whose name is cut before the title.
    fn worktree(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let branch = self.session.worktree.as_ref()?.branch.clone().map(SharedString::from);
        let name = div().min_w_0().max_w(theme::BRANCH).truncate().text_color(cx.theme().muted_foreground);
        Some(
            h_flex()
                .min_w_0()
                .flex_shrink(8.)
                .gap(px(6.))
                .children(icons::worktree(&self.session, cx))
                .children(branch.map(|branch| name.child(branch))),
        )
    }

    /// Shows or hides the changes. It is in the row of tabs, and in the header while there are no tabs.
    pub(super) fn toggle(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let words = match (self.narrow(window), self.changes_seen(window)) {
            (true, true) if self.task.is_some() => "Show the task",
            (true, true) => "Show the conversation",
            (_, false) => "Show the changes",
            (false, true) => "Hide the changes",
        };
        let button = parts::untold("toggle-changes", IconName::PanelRight, words)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_changes(window, cx)));
        parts::keyed(button, words, &ToggleChanges, cx)
    }

    /// Gives the panel the whole width, and back.
    pub(super) fn widen(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (icon, words) = if self.whole {
            let task = self.task.is_some();
            (IconName::Minimize, if task { "Show the task too" } else { "Show the conversation too" })
        } else {
            (IconName::Maximize, "Use the whole width")
        };
        let button = parts::untold("widen", icon, words)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_whole(window, cx)));
        parts::keyed(button, words, &WidenPanel, cx)
    }

    /// Only the panel is there, and there is room for its tabs beside the title.
    pub(super) fn in_one_row(&self, window: &Window) -> bool {
        self.whole && self.changes_seen(window) && !self.narrow(window)
    }

    /// The title, which opens the menu of the session.
    fn title(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let session = self.session.clone();
        let shared = self.shared.clone();
        let title = SharedString::from(session.title.clone());
        let gap = px(6.);
        let name = h_flex()
            .w_full()
            .min_w_0()
            .gap(gap)
            .text_size(theme::READING)
            .font_weight(FontWeight::MEDIUM)
            .child(div().flex_1().min_w_0().child(secret::line("title", &title, cx)))
            .child(
                Icon::new(IconName::ChevronDown)
                    .with_size(theme::MARK)
                    .flex_none()
                    .text_color(cx.theme().muted_foreground),
            );
        let button = Button::new("open-title")
            .h(theme::SEND)
            .w_full()
            .min_w_0()
            .px(theme::NEAR)
            .border_0()
            // In a tab, the tab has the color.
            .bg(if self.shared.tabs.borrow().len() < 2 { cx.theme().sidebar_accent } else { transparent_black() })
            .rounded(theme::ROW_RADIUS)
            .accessibility_label(format!("{title}, {}, session menu", words::state(&self.session)))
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
        let whole = window.text_system().shape_line(one_line, theme::READING, &[run], None).width().ceil()
            + theme::NEAR * 2.
            + gap
            + theme::MARK;
        let cut = whole > theme::TITLE;
        let menu = div().id("title-menu").occlude().w(whole.min(theme::TITLE)).min_w_0().when(cut, |d| {
            d.tooltip(move |window, cx| {
                // Over the open menu it would hide the first rows.
                if crate::ui::in_menu(window) {
                    return cx.new(|_| EmptyView).into();
                }
                Tooltip::new(title.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx)
            })
        });
        let rows = move |view: &Entity<Self>, cx: &mut App| session_menu::rows(view, &session, &shared, cx);
        menu.child(Opens::new("title", "Session", &view, rows, button).wide(theme::TITLE, theme::TITLE))
    }

    /// The title. With more than one session open, a tab for each, as in the side panel.
    fn sessions(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let open = self.shared.tabs.borrow().clone();
        if open.len() < 2 {
            return self.title(window, cx).into_any_element();
        }
        let tabs: Vec<_> = open
            .iter()
            .map(|session| {
                if !session.is(&self.session.id) {
                    return self.other(session, cx).into_any_element();
                }
                let close = Button::new("close-session")
                    .ghost()
                    .size(CROSS)
                    .mr(theme::TIGHT)
                    .rounded(theme::SMALL_RADIUS)
                    .icon(Icon::new(IconName::Close).with_size(theme::MARK))
                    .accessibility_label("Close the tab")
                    .tooltip("Close the tab. The session goes on")
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(CloseTab)));
                h_flex()
                    .flex_none()
                    .rounded(theme::ROW_RADIUS)
                    .bg(cx.theme().sidebar_accent)
                    .child(self.title(window, cx))
                    .child(close)
                    .into_any_element()
            })
            .collect();
        let scroll = &self.shared.tab_row;
        let row = h_flex()
            .id("sessions")
            .role(Role::TabList)
            .aria_label("Open sessions")
            .min_w_0()
            .gap(theme::TIGHT)
            .overflow_x_scroll()
            .track_scroll(scroll)
            .children(tabs);
        let gone = -scroll.offset().x;
        h_flex()
            .relative()
            .flex_shrink_1()
            .min_w_0()
            .child(in_bar(row).flex().flex_shrink_1().min_w_0())
            .children(parts::fade_sides(gone, scroll.max_offset().x - gone, cx.theme().title_bar))
            .into_any_element()
    }

    /// The tab of a session that is not on the page. Its state stands in the sidebar only.
    fn other(&self, session: &Arc<Session>, cx: &mut Context<Self>) -> Button {
        let id = session.id.clone();
        let title = SharedString::from(session.title.clone());
        let name = div().max_w(theme::BRANCH).text_color(cx.theme().muted_foreground);
        let name = name.child(secret::line("tab", &title, cx));
        Button::new(ElementId::Name(format!("tab:{id}").into()))
            .ghost()
            .flex_none()
            .h(theme::SEND)
            .px(theme::NEAR)
            .rounded(theme::ROW_RADIUS)
            .role(Role::Tab)
            .accessibility_label(format!("{title}, {}", words::state(session)))
            .tooltip(title)
            .child(name.text_size(theme::BODY))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenSession { id: id.clone(), hit: None })))
    }

    pub(super) fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The usual one goes without saying.
        let account = self.session.account.as_ref().filter(|account| account.id.is_some());
        let muted = div().min_w_0().max_w(theme::BRANCH).truncate().text_color(cx.theme().muted_foreground);
        let content = h_flex().flex_1().min_w_0().gap(px(10.)).text_size(theme::SMALL);
        let content = if self.task.is_some() {
            content
        } else {
            content
                .child(self.sessions(window, cx))
                .children(account.map(|account| muted.child(account.name.clone())))
                .children(self.earlier(cx))
                .children(self.worktree(cx))
        };
        let content = content
            .when(!self.changes_seen(window), |d| d.child(div().flex_1()).child(in_bar(self.toggle(window, cx))))
            .when(self.in_one_row(window), |d| d.child(self.tabs(window, cx).pl(theme::CLOSE)));
        header(content, &self.shared, window, cx).into_any_element()
    }
}
