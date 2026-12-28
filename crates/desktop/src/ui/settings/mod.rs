//! Settings: one calm column for each page, with one thing that can be set in each row.

mod accounts;
mod agents;
mod archived;
mod computers;
mod diagnostics;
mod general;
mod import;
mod shortcuts;
mod usage;

use super::parts::{self, Toast, Tone};
use super::session_menu::Asked;
use super::sidebar::Go;
use super::{Shared, header, panel, scroll};
use crate::theme;
use agentmind_desktop::graph::Session;
use agents::Agents;
use archived::Archived;
use computers::Computers;
use diagnostics::Diagnostics;
use gpui_kit::component::button::{Button, ToggleGroup};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use import::Imports;
use shortcuts::Shortcuts;
use std::sync::Arc;
use usage::Usage;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Computers,
    Agents,
    General,
    Shortcuts,
    Usage,
    Import,
    Archived,
    Diagnostics,
}

impl Page {
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Shortcuts,
        Self::Usage,
        Self::Computers,
        Self::Agents,
        Self::Import,
        Self::Archived,
        Self::Diagnostics,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Computers => "Devices",
            Self::Agents => "Providers",
            Self::General => "General",
            Self::Shortcuts => "Keyboard shortcuts",
            Self::Usage => "Usage",
            Self::Import => "Import",
            Self::Archived => "Archived sessions",
            Self::Diagnostics => "Diagnostics",
        }
    }

    /// Pages of one group stand together in `ALL`.
    pub fn group(self) -> &'static str {
        match self {
            Self::Computers | Self::Agents => "Connections",
            Self::General | Self::Shortcuts | Self::Usage => "App",
            Self::Import | Self::Archived | Self::Diagnostics => "Data & privacy",
        }
    }

    /// Only where the name does not say what it is for.
    fn about(self) -> Option<&'static str> {
        match self {
            Self::Computers => Some("Your devices, and those of your team, share their sessions with each other."),
            Self::Shortcuts => Some("Click keys to change them. Esc stops, Backspace removes them."),
            _ => None,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Computers => Icon::new(assets::IconName::Laptop),
            Self::Agents => Icon::new(IconName::SquareTerminal),
            Self::General => Icon::new(IconName::Settings2),
            Self::Shortcuts => Icon::new(assets::IconName::Keyboard),
            Self::Usage => Icon::new(assets::IconName::ChartColumn),
            Self::Import => Icon::new(assets::IconName::Download),
            Self::Archived => Icon::new(assets::IconName::Archive),
            Self::Diagnostics => Icon::new(assets::IconName::Activity),
        }
    }
}

enum View {
    Computers(Entity<Computers>),
    Agents(Entity<Agents>),
    General,
    Shortcuts(Entity<Shortcuts>),
    Usage(Entity<Usage>),
    Import(Entity<Imports>),
    Archived(Entity<Archived>),
    Diagnostics(Entity<Diagnostics>),
}

/// Only the page on screen exists, so an invite is forgotten when its page closes.
pub struct Settings {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    pub page: Page,
    view: View,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<Go> for Settings {}
impl EventEmitter<Asked> for Settings {}

impl Focusable for Settings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Settings {
    pub fn new(
        shared: Shared,
        sessions: Vec<Arc<Session>>,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = View::General;
        let mut this = Self { shared, sessions, page, view, scroll: ScrollHandle::new(), focus: cx.focus_handle() };
        this.open(page, window, cx);
        cx.observe(&this.shared.updates, |_, _, cx| cx.notify()).detach();
        this
    }

    pub fn turn_to(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page {
            self.open(page, window, cx);
        }
    }

    fn open(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.view = match page {
            Page::Computers => View::Computers(cx.new(|cx| Computers::new(self.shared.clone(), window, cx))),
            Page::Agents => {
                View::Agents(cx.new(|cx| Agents::new(self.shared.clone(), self.sessions.clone(), window, cx)))
            }
            Page::General => View::General,
            Page::Shortcuts => View::Shortcuts(cx.new(Shortcuts::new)),
            Page::Usage => View::Usage(cx.new(|cx| Usage::new(self.shared.clone(), window, cx))),
            Page::Import => View::Import(cx.new(|cx| Imports::new(self.shared.clone(), cx))),
            Page::Archived => {
                let archived = cx.new(|cx| Archived::new(self.shared.clone(), self.sessions.clone(), window, cx));
                cx.subscribe(&archived, |_, _, go: &Go, cx| cx.emit(go.clone())).detach();
                cx.subscribe(&archived, |_, _, asked: &Asked, cx| cx.emit(asked.clone())).detach();
                View::Archived(archived)
            }
            Page::Diagnostics => {
                View::Diagnostics(cx.new(|cx| Diagnostics::new(self.shared.clone(), self.sessions.clone(), window, cx)))
            }
        };
        (self.page, self.scroll) = (page, ScrollHandle::new());
        cx.notify();
    }

    pub fn scroll(&self, pages: f32, cx: &mut Context<Self>) {
        scroll(&self.scroll, pages);
        cx.notify();
    }

    /// What happened in one session, on the page Diagnostics.
    pub fn happened(&mut self, id: &str, cx: &mut Context<Self>) {
        if let View::Diagnostics(page) = &self.view {
            page.update(cx, |page, cx| page.of_session(Some(id.into()), cx));
        }
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        match &self.view {
            View::Agents(agents) => agents.update(cx, |agents, cx| agents.show(sessions.clone(), cx)),
            View::Archived(archived) => archived.update(cx, |archived, cx| archived.show(sessions.clone(), cx)),
            View::Diagnostics(page) => page.update(cx, |page, cx| page.show(sessions.clone(), cx)),
            View::Computers(_) | View::General | View::Shortcuts(_) | View::Usage(_) | View::Import(_) => {}
        }
        self.sessions = sessions;
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scrolling = |view: AnyElement| {
            let page = div().pt(theme::WIDE).pb(theme::BEFORE_YOU).child(view);
            let width = if self.page == Page::Usage { theme::USAGE } else { theme::MEASURE };
            let page = div()
                .id("settings")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(wide(width, page));
            div()
                .size_full()
                .relative()
                .child(page)
                .child(parts::fades(&self.scroll, cx.theme().background, px(0.)))
                .child(Scrollbar::vertical(&self.scroll))
                .into_any_element()
        };
        let view = match &self.view {
            View::Computers(view) => scrolling(view.clone().into_any_element()),
            View::Agents(view) => scrolling(view.clone().into_any_element()),
            View::General => scrolling(general::page(&self.shared, &cx.entity(), cx).into_any_element()),
            View::Shortcuts(view) => scrolling(view.clone().into_any_element()),
            View::Usage(view) => scrolling(view.clone().into_any_element()),
            View::Import(view) => scrolling(view.clone().into_any_element()),
            View::Diagnostics(view) => scrolling(view.clone().into_any_element()),
            // It can be long, so it is a list, which scrolls by itself.
            View::Archived(view) => view.clone().into_any_element(),
        };
        let page = v_flex().id("settings-page").track_focus(&self.focus).size_full().text_size(theme::BODY);
        page.child(header(div(), &self.shared, window, cx)).child(div().flex_1().min_h_0().child(view))
    }
}

/// The middle of the page, where everything stands.
fn column(content: impl IntoElement) -> Div {
    wide(theme::MEASURE, content)
}

fn wide(width: Pixels, content: impl IntoElement) -> Div {
    h_flex().w_full().justify_center().px(theme::PAGE).child(div().w_full().max_w(width).child(content))
}

/// A few choices of which one holds, on a ground of their own, so that those which are not chosen are buttons too.
pub(super) fn choice(choices: ToggleGroup, cx: &App) -> Div {
    div().flex_none().p(px(2.)).rounded(theme::RADIUS).bg(cx.theme().muted).child(choices.single().gap(px(2.)))
}

/// What a row says below its name, and whether that is a problem.
type Note = Result<SharedString, SharedString>;

/// The name of a page, and what it is for where that needs a word.
fn heading(page: Page, cx: &App) -> Div {
    let name = div()
        .id("title")
        .role(Role::Heading)
        .text_size(theme::HEADING)
        .line_height(theme::SETTING_TITLE)
        .child(page.name());
    let about =
        page.about().map(|about| div().text_size(theme::READING).text_color(cx.theme().muted_foreground).child(about));
    v_flex().pt(theme::NEAR).pb(theme::WIDE).gap(theme::TIGHT).child(name).children(about)
}

/// Rows that belong together, on one surface. The tray around it names them, and says below what to know about them.
fn card(
    name: impl IntoElement,
    state: Option<AnyElement>,
    rows: impl IntoIterator<Item = AnyElement>,
    foot: Option<&'static str>,
    cx: &App,
) -> Div {
    let rows = rows.into_iter().enumerate().map(|(ix, row)| {
        div().px(theme::NEAR).when(ix > 0, |d| d.border_t_1().border_color(cx.theme().sidebar_accent)).child(row)
    });
    panel::tray(cx)
        .w_full()
        .child(named(name, state, cx))
        .child(panel::surface(cx).children(rows))
        .children(foot.map(|foot| on_tray(cx).pt(theme::CLOSE).pb(theme::TIGHT).child(div().min_w_0().child(foot))))
}

fn on_tray(cx: &App) -> Div {
    h_flex().px(theme::NEAR).gap(theme::NEAR).text_size(theme::SMALL).text_color(cx.theme().muted_foreground)
}

/// The top of a tray: the name of its group, and at the right its state or a control.
fn named(name: impl IntoElement, state: Option<AnyElement>, cx: &App) -> Div {
    on_tray(cx)
        .min_h(theme::NAV_ROW)
        .pb(theme::TIGHT)
        .child(div().flex_1().min_w_0().overflow_hidden().child(name))
        .children(state)
}

/// What it is and its present state, and one control.
fn row(id: impl Into<ElementId>, name: impl IntoElement, note: Note, control: impl IntoElement, cx: &App) -> Div {
    line(name, say(id, note, cx), control)
}

/// Two lines and a control. In a narrow window the control goes below.
fn line(name: impl IntoElement, below: impl IntoElement, control: impl IntoElement) -> Div {
    let text = v_flex()
        .flex_1()
        .min_w(theme::SETTING)
        .gap(px(2.))
        .child(div().font_weight(FontWeight::MEDIUM).child(name))
        .child(below);
    h_flex()
        .flex_wrap()
        .min_h(theme::SETTING_ROW)
        .gap_x(theme::WIDE)
        .gap_y(theme::CLOSE)
        .py(theme::NEAR)
        .child(text)
        .child(div().flex_none().max_w_full().child(control))
}

/// Read aloud when it changes. `about` tells one such line from the others.
fn say(about: impl Into<ElementId>, note: Note, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (role, color) =
        if note.is_ok() { (Role::Status, theme.muted_foreground) } else { (Role::Alert, theme::danger(theme)) };
    let words = Some(note.unwrap_or_else(|why| why)).filter(|words| !words.is_empty()); // An empty line would be as high as one with words.
    div().id(about).role(role).text_color(color).children(words)
}

fn quiet_button(id: impl Into<ElementId>, label: impl Into<SharedString>, _: &App) -> Button {
    parts::normal(id, label)
}

/// The rows of a panel that are still being read, and for a screen reader what is.
fn still_loading(id: &'static str, words: &'static str, window: &mut Window, cx: &mut App) -> AnyElement {
    let rows = v_flex().id(id).role(Role::Status).aria_label(words);
    let shape = parts::shape(id, window, cx, |cx| {
        let row = |width: f32| {
            h_flex()
                .h(theme::NAV_ROW + theme::CLOSE * 2.)
                .justify_between()
                .child(parts::bar(relative(width), cx))
                .child(parts::bar(relative(0.2), cx))
        };
        v_flex().children([0.25, 0.18, 0.3].map(row)).into_any_element()
    });
    rows.h((theme::NAV_ROW + theme::CLOSE * 2.) * 3.).child(shape).into_any_element()
}

/// Shows how something ended that began on a page, and still tells of a failure when the page has closed.
fn finish<V: 'static>(
    page: &WeakEntity<V>,
    failed: Option<String>,
    cx: &mut AsyncWindowContext,
    show: impl FnOnce(&mut V, &mut Window, &mut Context<V>),
) {
    if page.update_in(cx, show).is_err()
        && let Some(why) = failed
    {
        let _ =
            cx.update(|window, cx| Toast::new("settings", Tone::Bad, "That did not work").about(why).show(window, cx));
    }
}
