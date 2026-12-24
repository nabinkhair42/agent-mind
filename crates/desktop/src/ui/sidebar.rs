//! The way through the app, beside every page: actions, the board, and each project with its sessions.

use super::settings::Page;
use super::{Down, Open, OpenSettings, Shared, Up, icons, secret, toggle_at};
use crate::theme;
use agentmind_desktop::board::{Column, difference};
use agentmind_desktop::graph::Session;
use agentmind_desktop::sidebar::{Line, hold, lines};
use agentmind_desktop::{app, words};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

/// The space inside a row at its sides, and what it leaves for the icon and the text.
const PAD: Pixels = px(7.);
/// SIDEBAR without the line at its side, twice CLOSE around the row, the row's own ring and twice PAD.
const ROW: Pixels = px(224.);

/// Where a row leads.
#[derive(Clone, PartialEq)]
pub enum Go {
    NewTask,
    Search,
    Board,
    Project(String),
    Session(String),
    /// Shows or folds the finished sessions of a project.
    Finished(String),
    Settings(Page),
    /// Out of Settings.
    Back,
}

pub struct Sidebar {
    shared: Shared,
    focus: FocusHandle,
    sessions: Vec<Arc<Session>>,
    unfolded: HashSet<String>,
    lines: Vec<Line>,
    list: ListState,
    /// The page on screen: the board, the board of one project, a session, or a page of Settings.
    page: Go,
    /// The row the arrow keys are on.
    cursor: Go,
    /// Rows keep their places while the pointer is over them.
    pointed: bool,
}

impl EventEmitter<Go> for Sidebar {}

impl Focusable for Sidebar {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Sidebar {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        Self {
            shared,
            focus: cx.focus_handle().tab_stop(true),
            sessions: Vec::new(),
            unfolded: HashSet::new(),
            lines: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, theme::CARDS_AHEAD),
            page: Go::Board,
            cursor: Go::Board,
            pointed: false,
        }
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        self.sessions = sessions;
        // The marks stay true; the order waits until the pointer has left.
        if self.pointed && hold(&mut self.lines, &self.sessions) {
            return cx.notify();
        }
        self.arrange(cx);
    }

    /// Nothing tells it that the pointer has left when it is taken away from below it.
    pub fn hidden(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.pointed) {
            self.arrange(cx);
        }
    }

    pub fn turn_to(&mut self, page: Go, cx: &mut Context<Self>) {
        (self.page, self.cursor) = (page.clone(), page);
        if !self.pointed {
            self.arrange(cx);
            self.reveal();
        }
        cx.notify();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let current = if let Go::Session(id) = &self.page { Some(id.as_str()) } else { None };
        let new = lines(&self.sessions, &self.unfolded, current);
        let (range, count) = difference(&self.lines, &new);
        if !range.is_empty() || count > 0 {
            // A list keeps the row at its top in view, so new rows above it would be out of sight.
            let top = self.list.logical_scroll_top();
            self.list.splice(range, count);
            if top.item_ix == 0 && top.offset_in_item <= px(0.) {
                self.list.scroll_to(ListOffset::default());
            }
        }
        self.lines = new;
        cx.notify();
    }

    /// The session before or after the one on screen, in the order of the rows.
    pub fn beside(&self, step: isize) -> Option<String> {
        let ids: Vec<&String> = self.lines.iter().filter_map(|line| if let Line::Session(s) = line { Some(&s.id) } else { None }).collect();
        let at = ids.iter().position(|id| self.page == Go::Session(id.to_string()))?;
        ids.get(at.checked_add_signed(step)?).map(|id| id.to_string())
    }

    fn in_settings(&self) -> bool {
        matches!(self.page, Go::Settings(_))
    }

    fn reveal(&self) {
        if let Some(ix) = self.lines.iter().position(|line| target(line) == self.cursor) {
            self.list.scroll_to_reveal_item(ix);
        }
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let mut rows = vec![Go::NewTask, Go::Search, Go::Board];
        if self.in_settings() {
            rows = vec![Go::Back];
            rows.extend(Page::ALL.map(Go::Settings));
        } else {
            rows.extend(self.lines.iter().map(target));
            rows.push(Go::Settings(Page::Computers));
        }
        let at = rows.iter().position(|row| *row == self.cursor).unwrap_or(0);
        if let Some(row) = at.checked_add_signed(step).and_then(|ix| rows.get(ix)) {
            self.cursor = row.clone();
            self.reveal();
            cx.notify();
        }
    }

    fn press(&mut self, go: Go, cx: &mut Context<Self>) {
        self.cursor = go.clone();
        if let Go::Finished(project) = go {
            if !self.unfolded.remove(&project) {
                self.unfolded.insert(project);
            }
            return self.arrange(cx);
        }
        cx.emit(go);
    }

    /// What every row shares: that it can be clicked, reached with the arrow keys, and be the page on screen.
    fn button(&self, id: impl Into<ElementId>, go: Go, label: String, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let here = self.page == go;
        let focused = self.cursor == go && self.focus.is_focused(window) && window.last_input_was_keyboard();
        h_flex()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(here)
            .w_full()
            .min_w_0()
            .h(theme::NAV_ROW)
            .px(PAD)
            .gap(theme::CLOSE)
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .map(|d| match here {
                true => d.bg(theme.sidebar_accent).text_color(theme.foreground),
                false => d.hover(|d| d.bg(theme.list_hover)),
            })
            .when(focused, |d| d.border_color(theme.ring))
            .on_click(cx.listener(move |this, _, _, cx| this.press(go.clone(), cx)))
    }

    /// New task, Search and Board, or the pages of Settings.
    fn action(&self, go: Go, name: &'static str, key: &'static str, icon: Icon, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let here = self.page == go;
        // The shortcut shows under the pointer, and on the row the arrow keys are on.
        let shown = self.cursor == go && self.focus.is_focused(window) && window.last_input_was_keyboard();
        let row = self.button(name, go, name.to_string(), window, cx);
        let theme = cx.theme();
        let icon = icon.with_size(theme::ICON).flex_none().text_color(if here { theme.foreground } else { theme::label(theme) });
        let key = (!key.is_empty()).then(|| {
            let key = div().flex_none().text_size(theme::SMALL).text_color(theme::label(theme)).child(shortcut(key));
            key.when(!shown, |d| d.invisible().group_hover(name, |d| d.visible()))
        });
        row.group(name)
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(key)
            .test_support()
            .into_any_element()
    }

    fn line(&self, ix: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (line, go) = (&self.lines[ix], target(&self.lines[ix]));
        let row = div().w_full().px(theme::CLOSE).pb(px(2.));
        match line {
            Line::Project { name, open } => {
                let short = words::project(name).to_string();
                let icon = if *open > 0 || self.unfolded.contains(name) { IconName::FolderOpen } else { IconName::Folder };
                let room = ROW - theme::ICON - theme::CLOSE;
                let button = self.button(ElementId::Name(format!("project:{name}").into()), go, format!("{short}, {open} open"), window, cx);
                let (title, cut) = secret::fading("project", &short, room, window, cx);
                row.pt(theme::CLOSE)
                    .child(
                        button
                            .child(Icon::new(icon).with_size(theme::ICON).flex_none().text_color(theme::label(cx.theme())))
                            .child(div().flex_1().min_w_0().child(title))
                            .when(cut, |d| in_full(d, short.into()))
                            .test_support(),
                    )
                    .into_any_element()
            }
            Line::Finished { project, count, shown } => {
                let icon = if *shown { IconName::ChevronDown } else { IconName::ChevronRight };
                let label = format!("{count} finished in {}", words::project(project));
                row.child(
                    self.button(ElementId::Name(format!("finished:{project}").into()), go, label, window, cx)
                        .aria_expanded(*shown)
                        .pl(theme::INDENT)
                        .text_color(theme::label(cx.theme()))
                        .child(div().flex_1().font_features(theme::numbers()).child(format!("{count} finished")))
                        .child(Icon::new(icon).with_size(theme::MARK))
                        .test_support(),
                )
                .into_any_element()
            }
            Line::Session(session) => {
                let label = format!("{}, {}", session.title, words::state(session));
                let state = state(session, cx);
                let room = ROW + PAD - theme::INDENT - if state.is_some() { theme::CLOSE + theme::SMALL_ICON } else { px(0.) };
                let (title, cut) = secret::fading("title", &session.title, room, window, cx);
                let button = self.button(ElementId::Name(format!("row:{}", session.id).into()), go, label, window, cx);
                row.child(
                    button
                        .pl(theme::INDENT)
                        .child(div().flex_1().min_w_0().child(title))
                        .when(cut, |d| in_full(d, session.title.clone().into()))
                        .children(state.map(|state| div().flex_none().w(theme::SMALL_ICON).flex().justify_center().child(state)))
                        .test_support(),
                )
                .into_any_element()
            }
        }
    }

    /// This computer, by its name: AgentMind has no accounts. It leads to Settings.
    fn user(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = self.shared.name.borrow().clone().unwrap_or_else(|| app::THIS_COMPUTER.into());
        let quiet = theme::label(cx.theme());
        self.button("user", Go::Settings(Page::Computers), format!("{name}, settings"), window, cx)
            .tooltip(|window, cx| Tooltip::new("Settings").action(&OpenSettings, Some("Shell")).build(window, cx))
            .child(Icon::new(assets::IconName::Laptop).with_size(theme::ICON).flex_none().text_color(quiet))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(Icon::new(IconName::Settings).with_size(theme::ICON).flex_none().text_color(quiet))
            .test_support()
    }
}

/// The whole text beside the row, where it covers no other row.
fn in_full(row: Stateful<Div>, text: SharedString) -> Stateful<Div> {
    let place = Rc::new(Cell::new(Bounds::default()));
    let now = place.clone();
    row.on_prepaint(move |bounds, _, _| now.set(bounds)).tooltip(move |window, cx| {
        // It would appear at the pointer.
        let (row, pointer) = (place.get(), window.mouse_position());
        let tip = Tooltip::new(text.clone()).max_w(theme::DIALOG_WIDTH);
        tip.ml(theme::SIDEBAR + theme::TIGHT - pointer.x).mt(row.top() - pointer.y).build(window, cx)
    })
}

fn target(line: &Line) -> Go {
    match line {
        Line::Project { name, .. } => Go::Project(name.clone()),
        Line::Session(session) => Go::Session(session.id.clone()),
        Line::Finished { project, .. } => Go::Finished(project.clone()),
    }
}

/// A dot when it needs the person, a ring while it works.
fn state(session: &Session, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    match Column::of(session) {
        Column::NeedsYou => {
            let color = if session.needs_you.is_some() { theme.link } else { theme::danger(theme) };
            Some(div().size(theme::DOT).rounded_full().bg(color).into_any_element())
        }
        Column::Working => Some(Spinner::new().icon(IconName::LoaderCircle).with_size(theme::MARK).color(theme::label(theme)).into_any_element()),
        _ => None,
    }
}

fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘{key}") } else { format!("Ctrl+{key}") }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = if self.in_settings() {
            let mut rows = vec![div().pb(theme::NEAR).child(self.action(Go::Back, "Back to app", "", Icon::new(IconName::ArrowLeft), window, cx)).into_any_element()];
            rows.extend(Page::ALL.map(|page| self.action(Go::Settings(page), page.name(), "", page.icon(), window, cx)));
            rows
        } else {
            vec![
            self.action(Go::NewTask, "New task", "N", Icon::new(IconName::Plus), window, cx),
            self.action(Go::Search, "Search", "K", Icon::new(IconName::Search), window, cx),
            self.action(Go::Board, "Board", "", Icon::new(assets::IconName::SquareKanban), window, cx),
            ]
        };
        let actions = v_flex().flex_none().w_full().px(theme::CLOSE).pt(theme::TIGHT).pb(theme::CLOSE).gap(px(2.)).children(actions);
        let theme = cx.theme();
        let (side, line) = (theme.sidebar, theme.border);
        let view = v_flex()
            .id("sidebar")
            .key_context("Cards")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.press(this.cursor.clone(), cx)))
            .on_hover(cx.listener(|this, pointed: &bool, _, cx| {
                this.pointed = *pointed;
                if !pointed {
                    this.arrange(cx);
                }
            }))
            .size_full()
            .text_size(theme::BODY)
            .text_color(cx.theme().sidebar_foreground);

        let top = TitleBar::new().window_controls(false).h(theme::HEADER).pl(toggle_at(window) + theme::TOGGLE + theme::CLOSE).bg(side).border_b_0();
        let name = h_flex().gap(theme::CLOSE).child(icons::agentmind().with_size(theme::ICON)).child(div().font_weight(FontWeight::SEMIBOLD).child("AgentMind"));
        let view = view
            .bg(side)
            .border_r_1()
            .border_color(line)
            // The window can be moved by its top row, where its button lies.
            .child(div().id("sidebar-top").flex_none().w_full().child(top.child(name)))
            .child(actions);
        if self.in_settings() {
            return view;
        }
        let rows = list(self.list.clone(), cx.processor(|this, ix, window, cx| this.line(ix, window, cx))).size_full();
        view
            .child(
                div()
                    .id("projects")
                    .role(Role::List)
                    .aria_label("Projects")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(rows)
                    .child(Scrollbar::vertical(&self.list)),
            )
            .child(h_flex().flex_none().h(theme::FOOTER).px(theme::CLOSE).child(self.user(window, cx)))
    }
}
