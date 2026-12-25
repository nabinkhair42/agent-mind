//! The way through the app, beside every page: actions, the board, and each project with its sessions.

use super::session_menu::{self, Asked, What};
use super::settings::Page;
use super::{Down, Left, Open, OpenSettings, Right, Shared, Up, icons, in_menu, now, secret, toggle_at};
use crate::theme;
use agentmind_desktop::board::{Column, difference};
use agentmind_desktop::graph::Session;
use agentmind_desktop::kept::stays;
use agentmind_desktop::sidebar::{Line, hold, lines};
use agentmind_desktop::{app, words};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, ShowContextMenu};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// The space inside a row at its sides, and what it leaves for the icon and the text.
const PAD: Pixels = px(7.);
/// SIDEBAR without the line at its side, twice CLOSE around the row, the row's own ring and twice PAD.
const ROW: Pixels = px(224.);
/// How long the pointer rests on a session before its card comes, and how long the card stays on the way to another row.
const REST: Duration = Duration::from_millis(400);
const LINGER: Duration = Duration::from_millis(120);
/// Pin and Archive in a row.
const BUTTON: Pixels = px(22.);

/// Where a row leads.
#[derive(Clone, PartialEq)]
pub enum Go {
    NewTask,
    /// The same page as it was left, with how the last start ended.
    Task,
    Search,
    Board,
    Project(String),
    Session(String),
    /// The projects without an open session, which it shows or hides.
    More,
    Settings(Page),
    /// Out of Settings.
    Back,
}

pub struct Sidebar {
    shared: Shared,
    focus: FocusHandle,
    sessions: Vec<Arc<Session>>,
    lines: Vec<Line>,
    list: ListState,
    /// The page on screen: the board, the board of one project, a session, or a page of Settings.
    page: Go,
    /// The row the arrow keys are on.
    cursor: Go,
    /// Which of the buttons in that row they are on.
    button: Option<What>,
    /// In the row that the arrow keys are on.
    chosen: FocusHandle,
    /// The session below the pointer.
    hovered: Option<String>,
    /// The session whose card is open.
    card: Option<String>,
    /// Opens or closes the card in a moment.
    resting: Task<()>,
    /// Rows keep their places while the pointer is over them.
    pointed: bool,
    /// The projects without an open session are shown. Not at a start, and nothing remembers it.
    more: bool,
}

impl EventEmitter<Go> for Sidebar {}
impl EventEmitter<Asked> for Sidebar {}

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
            lines: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, theme::CARDS_AHEAD),
            page: Go::Board,
            cursor: Go::Board,
            button: None,
            chosen: cx.focus_handle(),
            hovered: None,
            card: None,
            resting: Task::ready(()),
            pointed: false,
            more: false,
        }
    }

    /// `now` when the person asked for what is new.
    pub fn show(&mut self, sessions: Vec<Arc<Session>>, now: bool, cx: &mut Context<Self>) {
        self.sessions = sessions;
        // The marks stay true; the order waits until the pointer has left.
        if !now && self.pointed && hold(&mut self.lines, &self.sessions) {
            return cx.notify();
        }
        self.arrange(cx);
    }

    /// Nothing tells it that the pointer has left when it is taken away from below it.
    pub fn hidden(&mut self, cx: &mut Context<Self>) {
        self.hovered = None;
        self.put_away(cx);
        if std::mem::take(&mut self.pointed) {
            self.arrange(cx);
        }
    }

    pub fn turn_to(&mut self, page: Go, cx: &mut Context<Self>) {
        (self.page, self.cursor, self.button) = (page.clone(), page, None);
        self.put_away(cx);
        if !self.pointed {
            self.arrange(cx);
            self.reveal();
        }
        cx.notify();
    }

    /// The pointer came to a session or left one. An open card changes to the next session at once.
    fn rest(&mut self, on: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if on.is_some() && self.card.is_some() {
            (self.card, self.resting) = (on, Task::ready(()));
            return cx.notify();
        }
        let wait = if on.is_some() { REST } else { LINGER };
        self.resting = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.card = on.filter(|_| !in_menu(window));
                cx.notify();
            });
        });
    }

    /// Closes the card, until the pointer comes to a session again.
    pub fn put_away(&mut self, cx: &mut Context<Self>) {
        self.resting = Task::ready(());
        if self.card.take().is_some() {
            cx.notify();
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let (current, project) = match &self.page {
            Go::Session(id) => (Some(id.as_str()), None),
            Go::Project(name) => (None, Some(name.as_str())),
            _ => (None, None),
        };
        let new = lines(&self.sessions, &self.shared.kept().pinned, current, project, self.more);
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
        if let Some(ix) = self.lines.iter().position(|line| target(line).as_ref() == Some(&self.cursor)) {
            self.list.scroll_to_reveal_item(ix);
        }
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let mut rows = vec![Go::NewTask, Go::Search, Go::Board];
        if self.in_settings() {
            rows = vec![Go::Back];
            rows.extend(Page::ALL.map(Go::Settings));
        } else {
            rows.extend(self.lines.iter().filter_map(target));
            rows.push(Go::Settings(Page::Computers));
        }
        let at = rows.iter().position(|row| *row == self.cursor).unwrap_or(0);
        if let Some(row) = at.checked_add_signed(step).and_then(|ix| rows.get(ix)) {
            (self.cursor, self.button) = (row.clone(), None);
            self.reveal();
            cx.notify();
        }
    }

    fn press(&mut self, go: Go, cx: &mut Context<Self>) {
        (self.cursor, self.button) = (go.clone(), None);
        if go == Go::More {
            self.more = !self.more;
            return self.arrange(cx);
        }
        cx.emit(go);
    }

    /// The session that the arrow keys are on.
    fn chosen(&self) -> Option<&Arc<Session>> {
        self.lines.iter().find_map(|line| if let Line::Session(s) = line { Some(s) } else { None }.filter(|s| self.cursor == Go::Session(s.id.clone())))
    }

    /// To the next button in the row of the arrow keys, and from the first one back to the row itself.
    fn across(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(session) = self.chosen() else { return };
        let mut stops = vec![None];
        stops.extend(buttons(session).iter().map(|what| Some(*what)));
        let at = stops.iter().position(|stop| *stop == self.button).unwrap_or(0);
        if let Some(stop) = at.checked_add_signed(step).and_then(|ix| stops.get(ix)) {
            self.button = *stop;
            cx.notify();
        }
    }

    fn enter(&mut self, cx: &mut Context<Self>) {
        match (self.button, self.chosen()) {
            (Some(what), Some(session)) => self.ask(session.id.clone(), what, cx),
            _ => self.press(self.cursor.clone(), cx),
        }
    }

    /// Pins or archives. The row moves away, so the pointer and the arrow keys have to leave it.
    fn ask(&mut self, id: String, what: What, cx: &mut Context<Self>) {
        (self.hovered, self.button) = (None, None);
        if what == What::Archive && self.cursor == Go::Session(id.clone()) {
            let rows: Vec<Go> = self.lines.iter().filter_map(target).collect();
            let at = rows.iter().position(|row| *row == self.cursor).unwrap_or(0);
            self.cursor = rows.get(at + 1).or(rows.get(at.wrapping_sub(1))).cloned().unwrap_or(Go::Board);
        }
        cx.emit(Asked { id, what });
    }

    fn lit(&self, go: &Go, window: &Window) -> bool {
        self.cursor == *go && self.focus.is_focused(window) && window.last_input_was_keyboard()
    }

    /// What every row shares: that it can be clicked, reached with the arrow keys, and be the page on screen.
    fn button(&self, id: impl Into<ElementId>, go: Go, label: String, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let here = self.page == go;
        let focused = self.lit(&go, window) && self.button.is_none();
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
        let shown = self.lit(&go, window);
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
        let row = div().w_full().px(theme::CLOSE).pb(px(2.));
        match &self.lines[ix] {
            Line::Pinned => {
                let quiet = theme::label(cx.theme());
                let heading = h_flex().h(theme::NAV_ROW).px(PAD + px(1.)).gap(theme::CLOSE).text_color(quiet);
                row.pt(theme::CLOSE).child(heading.child(Icon::new(assets::IconName::Pin).with_size(theme::ICON).flex_none()).child("Pinned")).into_any_element()
            }
            Line::Project { name, open } => {
                let go = Go::Project(name.clone());
                let short = words::project(name).to_string();
                let shows = matches!(self.lines.get(ix + 1), Some(Line::Session(_)));
                let icon = if shows { IconName::FolderOpen } else { IconName::Folder };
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
            Line::More { count, open } => {
                let text = words::count(*count, "more project");
                let icon = if *open { IconName::ChevronDown } else { IconName::ChevronRight };
                let button = self.button("more-projects", Go::More, text.clone(), window, cx).aria_expanded(*open).text_color(theme::label(cx.theme()));
                row.pt(theme::CLOSE).child(button.child(Icon::new(icon).with_size(theme::ICON).flex_none()).child(text).test_support()).into_any_element()
            }
            Line::Session(session) => {
                let go = Go::Session(session.id.clone());
                let unread = self.shared.kept().unread.contains(&session.id);
                let label = format!("{}, {}{}", session.title, if unread { "unread, " } else { "" }, words::state(session));
                let worktree = words::worktree(session);
                let label = worktree.iter().fold(label, |label, worktree| format!("{label}, {worktree}"));
                let lit = self.lit(&go, window);
                let state = if lit || self.hovered.as_ref() == Some(&session.id) {
                    Some((self.buttons(session, lit, cx), BUTTON * buttons(session).len() as f32))
                } else {
                    state(session, unread, cx).map(|state| (state, theme::SMALL_ICON))
                };
                let marked = if worktree.is_some() { theme::CLOSE + theme::MARK } else { px(0.) };
                let room = ROW + PAD - theme::INDENT - marked - state.as_ref().map_or(px(0.), |(_, wide)| theme::CLOSE + *wide);
                let (title, _) = secret::fading("title", &session.title, room, window, cx);
                let id = session.id.clone();
                let button = self
                    .button(ElementId::Name(format!("row:{}", session.id).into()), go, label, window, cx)
                    .pl(theme::INDENT)
                    .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                        if *hovered {
                            this.hovered = Some(id.clone());
                            this.rest(Some(id.clone()), window, cx);
                        } else if this.hovered.as_ref() == Some(&id) {
                            this.hovered = None;
                            this.rest(None, window, cx);
                        }
                        cx.notify();
                    }))
                    .child(div().flex_1().min_w_0().child(title))
                    .children(icons::worktree(session, cx))
                    .children(state.map(|(state, wide)| div().flex_none().w(wide).flex().justify_center().child(state)))
                    .when(lit, |d| d.child(session_menu::chosen(&self.chosen)))
                    .test_support();
                let (view, session, shared) = (cx.entity(), session.clone(), self.shared.clone());
                let button = session_menu::letters(button, &view, &session);
                let card = (self.card.as_ref() == Some(&session.id)).then(|| {
                    // Beside the sidebar. Near the bottom of the window it moves up.
                    let place = div().absolute().top_0().left(theme::SIDEBAR + theme::TIGHT);
                    place.child(deferred(anchored().snap_to_window_with_margin(theme::CLOSE).child(card(&session, self.computer(), window, cx))))
                });
                row.relative().children(card).child(button.context_menu(move |menu, window, cx| session_menu::menu(menu, &view, &session, &shared, window, cx))).into_any_element()
            }
        }
    }

    /// Pin and Archive, in place of the state mark.
    fn buttons(&self, session: &Session, lit: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (quiet, ring) = (theme::label(theme), theme.ring);
        let button = |what: &What| {
            let (what, id, (name, icon)) = (*what, session.id.clone(), session_menu::face(*what, &session.id, &self.shared));
            Button::new(name)
                .ghost()
                .size(BUTTON)
                .rounded(theme::ROW_RADIUS)
                // The arrow keys lead to it.
                .tab_stop(false)
                .icon(icon.with_size(theme::SMALL_ICON).text_color(quiet))
                .accessibility_label(name)
                .tooltip(name)
                .when(lit && self.button == Some(what), |b| b.border_1().border_color(ring))
                .on_click(cx.listener(move |this, _, _, cx| this.ask(id.clone(), what, cx)))
        };
        // A click here is not one on the row.
        h_flex().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(buttons(session).iter().map(button)).into_any_element()
    }

    /// The name of this computer.
    fn computer(&self) -> String {
        self.shared.name.borrow().clone().unwrap_or_else(|| app::THIS_COMPUTER.into())
    }

    /// This computer, by its name: AgentMind has no accounts. It leads to Settings.
    fn user(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = self.computer();
        let quiet = theme::label(cx.theme());
        self.button("user", Go::Settings(Page::Computers), format!("{name}, settings"), window, cx)
            .tooltip(|window, cx| Tooltip::new("Settings").action(&OpenSettings, Some("Shell")).build(window, cx))
            .child(Icon::new(assets::IconName::Laptop).with_size(theme::ICON).flex_none().text_color(quiet))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(Icon::new(IconName::Settings).with_size(theme::ICON).flex_none().text_color(quiet))
            .test_support()
    }
}

/// What a session is about, beside its row. It holds nothing to click, so the pointer goes through it.
fn card(session: &Session, here: String, window: &Window, cx: &App) -> Div {
    let theme = cx.theme();
    let quiet = theme.muted_foreground;
    let said = words::gist(session).map(|(text, asks)| {
        let text = secret::lines("gist", text, 2, cx);
        if !asks {
            return div().text_color(quiet).child(text);
        }
        let color = if session.needs_you.is_some() { theme.link } else { theme::danger(theme) };
        // The dot stands beside the first line.
        let dot = div().flex_none().h(px(18.)).flex().items_center().child(div().size(theme::DOT).rounded_full().bg(color));
        div().flex().gap(px(7.)).text_color(color).child(dot).child(div().min_w_0().child(text))
    });
    let fact = |icon: Icon, name: &str| {
        let icon = icon.with_size(theme::SMALL_ICON).flex_none();
        h_flex().h(px(28.)).min_w_0().gap(theme::CLOSE).child(icon).child(div().min_w_0().truncate().child(name.to_string()))
    };
    let computer = match words::computer(session) {
        Some(theirs) => fact(Icon::new(assets::IconName::Monitor), theirs),
        None => fact(Icon::new(assets::IconName::Laptop), &here),
    };
    v_flex()
        .w(theme::CARD)
        .max_w(window.viewport_size().width - theme::SIDEBAR - theme::TIGHT - theme::CLOSE)
        .rounded(theme::CARD_RADIUS)
        .border_1()
        .border_color(theme.foreground.opacity(0.08))
        .bg(theme.popover)
        .shadow_lg()
        .text_size(theme::BODY)
        .line_height(px(18.))
        .text_color(theme.foreground)
        .child(
            v_flex()
                .p(px(14.))
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .gap(theme::NEAR)
                        .child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).child(secret::lines("whole-title", &session.title, 3, cx)))
                        .child(div().flex_none().text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers()).child(words::ago(session.at, now()))),
                )
                .children(said),
        )
        .child(
            v_flex()
                .px(px(14.))
                .py(px(6.))
                .border_t_1()
                .border_color(theme.sidebar_accent)
                .text_color(quiet)
                .child(fact(Icon::new(IconName::Folder), words::project(&session.project)))
                .children(words::worktree(session).map(|words| fact(Icon::new(assets::IconName::FolderGit2), &words)))
                .child(computer)
                .children(words::agent(session.agent).map(|name| fact(icons::agent(session.agent), name))),
        )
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

/// None for a heading, which leads nowhere.
fn target(line: &Line) -> Option<Go> {
    match line {
        Line::Pinned => None,
        Line::Project { name, .. } => Some(Go::Project(name.clone())),
        Line::Session(session) => Some(Go::Session(session.id.clone())),
        Line::More { .. } => Some(Go::More),
    }
}

/// The buttons of a session's row. One that works or needs the person cannot be archived.
fn buttons(session: &Session) -> &'static [What] {
    if stays(session).is_some() { &[What::Pin] } else { &[What::Pin, What::Archive] }
}

/// A dot when it needs the person or is unread, a ring while it works.
fn state(session: &Session, unread: bool, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    match Column::of(session) {
        Column::NeedsYou => {
            let color = if session.needs_you.is_some() { theme.link } else { theme::danger(theme) };
            Some(div().size(theme::DOT).rounded_full().bg(color).into_any_element())
        }
        Column::Working => Some(Spinner::new().icon(IconName::LoaderCircle).with_size(theme::MARK).color(theme::label(theme)).into_any_element()),
        _ => unread.then(|| session_menu::unread(cx).into_any_element()),
    }
}

/// A fine line above and below the rows, only where some are scrolled away. Painted after the list, which knows its place only then.
fn edges(list: ListState) -> impl IntoElement {
    let paint = move |area: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let (above, all) = (-list.scroll_px_offset_for_scrollbar().y, list.max_offset_for_scrollbar().y);
        let mut line = |y| window.paint_quad(fill(Bounds::new(point(area.left(), y), size(area.size.width, px(1.))), cx.theme().sidebar_accent));
        if above > px(0.) {
            line(area.top());
        }
        if all - above >= px(1.) {
            line(area.bottom() - px(1.));
        }
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘{key}") } else { format!("Ctrl+{key}") }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = if self.in_settings() {
            let mut rows = vec![div().pb(theme::NEAR).child(self.action(Go::Back, "Back to app", "", Icon::new(IconName::ArrowLeft), window, cx)).into_any_element()];
            let mut group = "";
            for page in Page::ALL {
                if group != page.group() {
                    group = page.group();
                    let name = h_flex().h(theme::NAV_ROW).px(PAD + px(1.)).text_color(theme::label(cx.theme())).child(group);
                    rows.push(name.when(group != Page::ALL[0].group(), |d| d.mt(theme::NEAR)).into_any_element());
                }
                rows.push(self.action(Go::Settings(page), page.name(), "", page.icon(), window, cx));
            }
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
            .on_action(cx.listener(|this, _: &Left, _, cx| this.across(-1, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.across(1, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.enter(cx)))
            .on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| {
                this.put_away(cx);
                this.chosen.dispatch_action(&ShowContextMenu, window, cx);
            }))
            // A press opens the session or its menu, and scrolling takes the row away from below the pointer.
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.put_away(cx)))
            .on_scroll(cx.listener(|this, _, _, cx| this.put_away(cx)))
            .on_hover(cx.listener(|this, pointed: &bool, _, cx| {
                this.pointed = *pointed;
                if !pointed {
                    this.arrange(cx);
                }
            }))
            .size_full()
            .text_size(theme::BODY)
            .text_color(cx.theme().sidebar_foreground);

        let top = TitleBar::new().window_controls(false).h(theme::HEADER).pl(toggle_at(window, cx) + theme::TOGGLE + theme::CLOSE).bg(side).border_b_0();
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
                    .child(edges(self.list.clone()))
                    .child(Scrollbar::vertical(&self.list)),
            )
            .child(h_flex().flex_none().h(theme::FOOTER).px(theme::CLOSE).child(self.user(window, cx)))
    }
}
