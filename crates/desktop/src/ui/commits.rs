//! The commits of a session. Opening one shows its changes in the same place, with a way back.

use super::{Back, Down, Open, Up, parts, secret, still};
use crate::changes_view::{Changes, Place, Source, note};
use crate::theme;
use agentmind_desktop::app::shown_path;
use agentmind_desktop::graph::Commit;
use agentmind_desktop::words;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, IconName, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub struct Commits {
    /// None until they have been read.
    list: Option<Vec<Commit>>,
    today: String,
    session: String,
    place: Place,
    selected: usize,
    /// The one whose changes are shown.
    open: Option<Commit>,
    changes: Entity<Changes>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl Focusable for Commits {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.open.is_some() { self.changes.focus_handle(cx) } else { self.focus.clone() }
    }
}

impl Commits {
    pub fn new(changes: Entity<Changes>, cx: &mut Context<Self>) -> Self {
        let (focus, scroll) = (cx.focus_handle().tab_stop(true), UniformListScrollHandle::new());
        Self { list: None, today: String::new(), session: String::new(), place: Place::Here, selected: 0, open: None, changes, focus, scroll }
    }

    /// Another session: nothing of the one before stays.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        (self.list, self.open, self.selected, self.scroll) = (None, None, 0, UniformListScrollHandle::new());
        cx.notify();
    }

    pub fn show(&mut self, session: String, place: Place, list: Vec<Commit>, today: String, cx: &mut Context<Self>) {
        // A new commit comes first, so the selected one moves down.
        let chosen = self.list.as_ref().and_then(|old| old.get(self.selected)).map(|c| c.hash.clone());
        self.selected = list.iter().position(|c| Some(&c.hash) == chosen.as_ref()).unwrap_or(0);
        (self.session, self.place, self.list, self.today) = (session, place, Some(list), today);
        cx.notify();
    }

    pub fn count(&self) -> usize {
        self.list.as_ref().map_or(0, Vec::len)
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix.min(self.count().saturating_sub(1));
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commit) = self.list.as_ref().and_then(|list| list.get(ix)).cloned() else { return };
        let source = Source { session: self.session.clone(), place: self.place.clone(), commit: Some(commit.hash.clone()) };
        self.changes.update(cx, |changes, cx| changes.show(source, window, cx));
        (self.selected, self.open) = (ix, Some(commit));
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// The one that a search found, by its id and what it says.
    pub fn open_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = words::commit_of(self.list.as_deref().unwrap_or_default(), name) {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            self.open(ix, window, cx);
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// "1a2b3c4 · 31 Jan, 14:05".
    fn facts(&self, commit: &Commit) -> String {
        let short: String = commit.hash.chars().take(7).collect();
        [short, words::clock(&commit.at, &self.today)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
    }

    fn row(&self, ix: usize, focused: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let commit = self.list.as_ref()?.get(ix)?;
        let (message, facts, theme) = (first_line(commit), self.facts(commit), cx.theme());
        let selected = focused && ix == self.selected;
        let row = v_flex()
            .id(("commit", ix))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(format!("{message}, {facts}"))
            .aria_selected(ix == self.selected)
            .aria_position_in_set(ix + 1)
            .aria_size_of_set(self.count())
            .when(ix == self.selected, |d| d.aria_active_descendant())
            .w_full()
            .h(theme::COMMIT_ROW)
            .px(px(10.))
            .gap(px(2.))
            .justify_center()
            .rounded(theme::ROW_RADIUS)
            .border_1()
            .border_color(if selected { theme.ring } else { transparent_black() })
            .cursor_pointer()
            .hover(|d| d.bg(theme.list_hover))
            .child(div().text_size(theme::BODY).child(secret::line("commit", &message, cx)))
            .child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).font_features(theme::numbers()).child(facts))
            .on_click(cx.listener(move |this, _, window, cx| this.open(ix, window, cx)));
        Some(div().w_full().px(theme::ROW_SIDE).child(row).into_any_element())
    }

    fn one(&self, commit: &Commit, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (whole, quiet) = (SharedString::from(shown_path_lines(&commit.message)), cx.theme().muted_foreground);
        let back = parts::quiet("back-to-commits", "Commits")
            .icon(IconName::ArrowLeft)
            .accessibility_label("Back to the commits")
            .tooltip_with_action("Back to the commits", &Back, Some("Shell"))
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        let row = h_flex().w_full().h(theme::PANEL_HEADER).pl(theme::ROW_SIDE).pr(theme::NEAR).gap(theme::CLOSE).child(back).child(div().flex_1());
        let title = div()
            .id("commit-title")
            .px(theme::APART)
            .pb(theme::TIGHT)
            .text_size(theme::READING)
            .font_weight(FontWeight::MEDIUM)
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
            .child(secret::lines("commit", &first_line(commit), 3, cx));
        v_flex()
            .size_full()
            .on_action(cx.listener(|this, _: &Back, window, cx| this.close(window, cx)))
            .child(row.child(div().flex_none().text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers()).child(self.facts(commit))))
            .child(title)
            .child(div().flex_1().min_h_0().child(still(&self.changes, window)))
            .into_any_element()
    }
}

fn first_line(commit: &Commit) -> String {
    let line = shown_path(commit.message.lines().next().unwrap_or_default());
    if line.trim().is_empty() { "No message".into() } else { line }
}

fn shown_path_lines(message: &str) -> String {
    message.lines().map(shown_path).collect::<Vec<_>>().join("\n")
}

impl Render for Commits {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(commit) = self.open.clone() {
            return self.one(&commit, window, cx);
        }
        let page = div().id("commits").key_context("Cards").track_focus(&self.focus).relative().size_full();
        let Some(list) = &self.list else {
            let shape = parts::shape("commits", window, cx, |cx| {
                let row = |width: f32| v_flex().h(theme::COMMIT_ROW).px(theme::APART).gap(px(10.)).justify_center().child(parts::bar(relative(width), cx)).child(parts::bar(relative(0.25), cx));
                v_flex().py(theme::ROW_SIDE).children([0.6, 0.45, 0.7, 0.5].map(row)).into_any_element()
            });
            return page.role(Role::Status).aria_label("Reading the commits").child(shape).into_any_element();
        };
        if list.is_empty() {
            return page.child(note(Some("No commits"), "This session has not committed anything.", cx)).into_any_element();
        }
        let focused = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let rows = cx.processor(move |this, range: std::ops::Range<usize>, _, cx| range.filter_map(|ix| this.row(ix, focused, cx)).collect::<Vec<_>>());
        page.role(Role::ListBox)
            .aria_label("Commits")
            .on_action(cx.listener(|this, _: &Up, _, cx| this.select(this.selected.saturating_sub(1), cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.select(this.selected + 1, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.open(this.selected, window, cx)))
            .child(uniform_list("rows", list.len(), rows).track_scroll(&self.scroll).size_full().py(theme::ROW_SIDE))
            .child(Scrollbar::vertical(&self.scroll))
            .into_any_element()
    }
}
