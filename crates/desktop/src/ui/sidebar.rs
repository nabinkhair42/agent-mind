//! The way through the app, beside every page: actions, the board, and each project with its sessions.

use super::settings::Page;
use super::{Down, Open, OpenSettings, Shared, ToggleSidebar, Up, folded, on_mac, secret};
use crate::theme;
use agentmind_desktop::board::{Column, difference};
use agentmind_desktop::graph::Session;
use agentmind_desktop::layout::Look;
use agentmind_desktop::sidebar::{Line, lines};
use agentmind_desktop::{app, words};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::sync::Arc;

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
        if self.pointed {
            // The marks stay true; the order waits until the pointer has left.
            for line in &mut self.lines {
                if let Line::Session(session) = line
                    && let Some(now) = self.sessions.iter().find(|s| s.id == session.id)
                {
                    *session = now.clone();
                }
            }
            return cx.notify();
        }
        self.arrange(cx);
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
            self.list.splice(range, count);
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

    fn move_by(&mut self, step: isize, window: &Window, cx: &mut Context<Self>) {
        let mut rows = vec![Go::NewTask, Go::Search, Go::Board];
        if self.in_settings() {
            rows = vec![Go::Back];
            rows.extend(Page::ALL.map(Go::Settings));
        } else if !folded(&self.shared, window) {
            rows.extend(self.lines.iter().map(target));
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
            .px(px(7.))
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

    /// New task, Search and Board, or the pages of Settings. Only their icons are left in the strip.
    fn action(&self, go: Go, name: &'static str, key: &'static str, icon: Icon, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let strip = folded(&self.shared, window);
        let here = self.page == go;
        let waiting = self.sessions.iter().filter(|s| Column::of(s) == Column::NeedsYou).count();
        let alert = strip && go == Go::Board && waiting > 0;
        let label = match waiting {
            _ if !alert => name.to_string(),
            1 => format!("{name}, 1 session needs you"),
            n => format!("{name}, {n} sessions need you"),
        };
        let tip = SharedString::from(if key.is_empty() { label.clone() } else { format!("{label}  {}", shortcut(key)) });
        // The shortcut shows under the pointer, and on the row the arrow keys are on.
        let shown = self.cursor == go && self.focus.is_focused(window) && window.last_input_was_keyboard();
        let row = self.button(name, go, label, window, cx);
        let theme = cx.theme();
        let icon = icon.with_size(theme::ICON).flex_none().text_color(if here { theme.foreground } else { theme::label(theme) });
        if strip {
            let dot = div().absolute().top(px(4.)).right(px(4.)).size(theme::DOT).rounded_full().bg(theme.link);
            return row
                .relative()
                .size(theme::NAV_ROW)
                .child(icon)
                .when(alert, |d| d.child(dot))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .test_support()
                .into_any_element();
        }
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
                let button = self.button(ElementId::Name(format!("project:{name}").into()), go, format!("{short}, {open} open"), window, cx);
                row.pt(theme::CLOSE)
                    .child(
                        button
                            .child(Icon::new(icon).with_size(theme::ICON).flex_none().text_color(theme::label(cx.theme())))
                            .child(div().min_w_0().truncate().child(short))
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
                let title = SharedString::from(session.title.clone());
                let button = self.button(ElementId::Name(format!("row:{}", session.id).into()), go, label, window, cx);
                row.child(
                    button
                        .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                        .pl(theme::INDENT)
                        .child(div().flex_1().min_w_0().child(secret::line("title", &session.title, cx)))
                        .children(state(session, cx).map(|state| div().flex_none().w(theme::SMALL_ICON).flex().justify_center().child(state)))
                        .test_support(),
                )
                .into_any_element()
            }
        }
    }

    /// This computer, by its name: AgentMind has no accounts. In the strip only an icon is left.
    fn user(&self, strip: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (shared, this, quiet) = (self.shared.clone(), cx.entity().downgrade(), theme::label(cx.theme()));
        let name = SharedString::from(self.shared.name.borrow().clone().unwrap_or_else(|| app::THIS_COMPUTER.into()));
        let button = Button::new("user").ghost().accessibility_label(format!("{name}, settings"));
        let button = match strip {
            true => button.icon(Icon::new(IconName::Settings).text_color(quiet)).tooltip(name),
            false => button.w_full().h(theme::NAV_ROW).px(theme::CLOSE).rounded(theme::RADIUS).child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme::CLOSE)
                    .text_size(theme::BODY)
                    .text_color(cx.theme().sidebar_foreground)
                    .child(Icon::new(assets::IconName::Laptop).with_size(theme::ICON).flex_none().text_color(quiet))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(Icon::new(IconName::Settings).with_size(theme::SMALL_ICON).flex_none().text_color(quiet)),
            ),
        };
        button.dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
            let (now, this) = (shared.layout.get().look, this.clone());
            let open = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |_, cx| cx.emit(Go::Settings(Page::Computers)));
            };
            let settings = PopupMenuItem::new("Settings").action(Box::new(OpenSettings)).on_click(open);
            Look::ALL.into_iter().fold(menu.min_w(theme::MENU).item(settings).separator().label("Look"), |menu, (name, look)| {
                let shared = shared.clone();
                menu.item(PopupMenuItem::new(name).checked(look == now).on_click(move |_, window, cx| shared.look(look, window, cx)))
            })
        })
    }

    fn toggle(&self, strip: bool, cx: &App) -> impl IntoElement + use<> {
        let words = if strip { "Unfold the sidebar" } else { "Fold the sidebar" };
        Button::new("fold")
            .ghost()
            .icon(Icon::new(IconName::PanelLeft).text_color(theme::label(cx.theme())))
            .accessibility_label(words)
            .tooltip_with_action(words, &ToggleSidebar, Some("Shell"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
    }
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
        let strip = folded(&self.shared, window);
        let actions = if self.in_settings() {
            let mut rows = vec![div().pb(theme::CLOSE).child(self.action(Go::Back, "Back", "", Icon::new(IconName::ArrowLeft), window, cx)).into_any_element()];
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
        // In a narrow window there is no room to unfold it.
        let toggle = (window.viewport_size().width >= theme::ROOMY).then(|| self.toggle(strip, cx));
        let theme = cx.theme();
        let (side, line, canvas) = (theme.sidebar, theme.border, theme.title_bar);
        let top = |d: TitleBar| div().id("sidebar-top").flex_none().w_full().child(d.window_controls(false).h(theme::HEADER).border_color(line));

        let view = v_flex()
            .id("sidebar")
            .key_context("Cards")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, window, cx| this.move_by(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Down, window, cx| this.move_by(1, window, cx)))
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

        if strip {
            // The Mac's window buttons are wider than the strip, so it starts below them.
            let below = on_mac(window);
            let corner = TitleBar::new().pl(px(0.)).bg(if below { canvas } else { side }).when(!below, |d| d.border_b_0());
            let corner = if below { corner } else { corner.child(h_flex().w_full().justify_center().children(toggle.as_ref().map(|_| self.toggle(true, cx)))) };
            return view.child(top(corner)).child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .bg(side)
                    .border_r_1()
                    .border_color(line)
                    .when(below, |d| d.children(toggle.map(|toggle| div().pt(theme::CLOSE).child(toggle))))
                    .child(actions)
                    .child(div().flex_1())
                    .when(!self.in_settings(), |d| d.child(div().pb(theme::NEAR).child(self.user(true, cx)))),
            );
        }

        let view = view.bg(side).border_r_1().border_color(line).child(top(
            TitleBar::new().bg(side).border_b_0().pr(theme::CLOSE).child(h_flex().flex_1().justify_end().children(toggle)),
        ));
        if self.in_settings() {
            return view.child(actions);
        }
        let rows = list(self.list.clone(), cx.processor(|this, ix, window, cx| this.line(ix, window, cx))).size_full();
        view.child(actions)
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
            .child(h_flex().flex_none().h(theme::FOOTER).px(theme::CLOSE).child(self.user(false, cx)))
    }
}
