//! The row above a session: its title, its state and the button of the side panel.

use super::SessionView;
use crate::theme;
use crate::ui::icons::{self, mark};
use crate::ui::parts::{self, Tone};
use crate::ui::popup::Opens;
use crate::ui::session_menu::{self};
use crate::ui::{ToggleChanges, header, header_side, in_bar, secret, window_buttons};
use agentmind_desktop::words;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl SessionView {
    /// The state beside the title. Where the title needs the room, only the agent's icon, and the words under the pointer.
    pub(super) fn state(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        // What an earlier session asks can only be answered on its own page.
        let earlier = self.session.earlier_one();
        let show = earlier.clone().map(|earlier| {
            parts::small(parts::quiet("show-earlier", words::earlier(&earlier)))
                .on_click(cx.listener(move |this, _, window, cx| this.open(earlier.clone(), None, window, cx)))
        });
        let (session, theme) = (earlier.as_ref().unwrap_or(&self.session), cx.theme());
        let beside = self.changes_seen(window) && !self.narrow(window) && !self.whole && !buttons_at_right(window, cx);
        let changes = px(if beside { self.shared.layout.get().changes_width } else { 0. });
        let room = (self.page_width(window) - changes).max(theme::SMALLEST_CONVERSATION)
            - header_side(&self.shared, window, cx)
            - theme::NEAR;
        let (tone, beside) =
            (Tone::of(session), h_flex().flex_none().gap(theme::CLOSE).text_color(theme.muted_foreground));
        if room >= theme::WITH_STATE {
            // The usual one goes without saying.
            let added = session.account.as_ref().filter(|account| account.id.is_some());
            return beside
                .child(mark(session.agent, cx))
                .children(added.map(|account| div().child(account.name.clone())))
                .child(parts::badge(tone, words::state(session), cx))
                .children(show)
                .into_any_element();
        }
        let words = SharedString::from(format!(
            "{} · {}",
            words::with_account(words::agent(session.agent).unwrap_or("Unknown agent"), session.account.as_ref()),
            words::state(session)
        ));
        let beside = beside
            .h(theme::SMALL_BUTTON)
            .id("state")
            .role(Role::Image)
            .aria_label(words.clone())
            .child(icons::agent(session.agent).with_size(theme::MARK));
        h_flex()
            .flex_none()
            .child(
                beside
                    .child(parts::sign(tone, cx))
                    .tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx)),
            )
            .children(show)
            .into_any_element()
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
            (true, true) => "Show the conversation",
            (_, false) => "Show the changes",
            (false, true) => "Hide the changes",
        };
        let button = parts::untold("toggle-changes", IconName::PanelRight, words)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_changes(window, cx)));
        parts::keyed(button, words, &ToggleChanges, cx)
    }

    /// Gives the panel the whole width, and back.
    pub(super) fn widen(&self, cx: &mut Context<Self>) -> Button {
        let (icon, words) = if self.whole {
            (IconName::Minimize, "Show the conversation too")
        } else {
            (IconName::Maximize, "Use the whole width")
        };
        parts::icon("widen", icon, words).flex_none().on_click(cx.listener(|this, _, window, cx| {
            this.whole ^= true;
            // The prompt box may have the focus, and out of sight it would swallow every key.
            this.focus(window, cx);
            cx.notify();
        }))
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

    pub(super) fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let content = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(10.))
            .text_size(theme::SMALL)
            .child(self.title(window, cx))
            .child(self.state(window, cx))
            .children(self.worktree(cx))
            .when(!self.changes_seen(window), |d| d.child(div().flex_1()).child(in_bar(self.toggle(window, cx))))
            .when(self.in_one_row(window), |d| d.child(self.tabs(window, cx).pl(theme::CLOSE)));
        header(content, &self.shared, window, cx).into_any_element()
    }
}

/// Always on Windows, and on Linux when the app draws them there. The page header then goes over the panel too.
pub(super) fn buttons_at_right(window: &Window, cx: &App) -> bool {
    cfg!(windows) || !window_buttons(window, cx)[1].is_empty()
}
