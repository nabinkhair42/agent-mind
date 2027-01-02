mod drawn;

use super::menu::ShowBoard;
use super::session_menu::{Asked, Menus, What};
use super::settings::Page;
use super::{Down, Left, NewTask, Open, Right, Search, Shared, Up, icons, in_bar, in_menu, parts, toggle_at};
use crate::theme;
use agentmind_desktop::board::difference;
use agentmind_desktop::graph::Session;
use agentmind_desktop::kept::project_pin;
use agentmind_desktop::needs_you;
use agentmind_desktop::sidebar::{Line, Place, Unfolded, filling, hold, lines, same_places};
use drawn::{buttons, target};
use gpui_kit::component::menu::{AppMenuBar, ShowContextMenu};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

const PAD: Pixels = px(7.);
/// Beside the content of a row: the line of the sidebar, twice CLOSE around the row, its own ring and twice PAD.
const BESIDE: Pixels = px(33.);
/// How long the pointer rests before the card comes, and how long the card stays on the way to another row.
const REST: Duration = Duration::from_millis(400);
const LINGER: Duration = Duration::from_millis(120);
/// How long after the last move of the pointer the rows keep their places, so that none moves away below a click.
const HOLD: Duration = Duration::from_secs(1);
const BUTTON: Pixels = px(22.);
const OF_PROJECT: [What; 2] = [What::Pin, What::NewTask];

#[derive(Clone, PartialEq)]
pub enum Go {
    NewTask,
    /// The same page as it was left, with how the last start ended.
    Task,
    Search,
    Board,
    /// Every session that asks the person. The row is there while one does, or while its page is open.
    NeedsYou,
    Project(String),
    Session(String),
    /// The projects that are not listed, which it shows or hides.
    More,
    /// The same for the older sessions of this project, or for those that this session began.
    Rest(String),
    Settings(Page),
    Back,
}

pub struct Sidebar {
    shared: Shared,
    focus: FocusHandle,
    sessions: Vec<Arc<Session>>,
    lines: Vec<Line>,
    list: ListState,
    page: Go,
    cursor: Go,
    button: Option<What>,
    menus: Menus,
    /// The session below the pointer, or the project as `project_pin` names it.
    hovered: Option<String>,
    card: Option<String>,
    resting: Task<()>,
    /// While it is there, the rows keep their places.
    held: Option<Task<()>>,
    /// What the line below the list says while the first import fills it.
    filling: Option<String>,
    /// The left button went down here and did not come up yet.
    pressed: bool,
    unfolded: Unfolded,
    /// Only on Windows.
    pub menu: Option<Entity<AppMenuBar>>,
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
        cx.observe(&shared.updates, |_, _, cx| cx.notify()).detach();
        Self {
            shared,
            focus: cx.focus_handle().tab_stop(true),
            sessions: Vec::new(),
            lines: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, theme::CARDS_AHEAD),
            page: Go::Board,
            cursor: Go::Board,
            button: None,
            menus: Menus::new(cx),
            hovered: None,
            card: None,
            resting: Task::ready(()),
            held: None,
            filling: None,
            pressed: false,
            unfolded: Unfolded::default(),
            menu: super::menu::IN_WINDOW.then(|| AppMenuBar::new(cx)),
        }
    }

    /// `words` say how far the first import is, and while there are some the rows keep their places, see `filling`. At its
    /// end the whole list comes once.
    pub fn fills(&mut self, words: Option<String>, cx: &mut Context<Self>) {
        let ended = self.filling.is_some() && words.is_none();
        self.filling = words;
        if ended {
            self.arrange(false, cx);
        }
    }

    /// `now` when the person asked for what is new.
    pub fn show(&mut self, sessions: Vec<Arc<Session>>, now: bool, cx: &mut Context<Self>) {
        self.sessions = sessions;
        self.arrange(now, cx);
    }

    /// Nothing tells it that the pointer has left when it is taken away from below it.
    pub fn hidden(&mut self, cx: &mut Context<Self>) {
        self.hovered = None;
        self.put_away(cx);
        self.let_go(cx);
    }

    /// The pointer is somewhere else, or it rests. In another program a button can come up unheard.
    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        self.pressed = false;
        if self.held.take().is_some() {
            self.arrange(false, cx);
        }
    }

    fn hold(&mut self, cx: &mut Context<Self>) {
        self.held = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update(cx, |this, cx| if this.pressed { this.hold(cx) } else { this.let_go(cx) });
        }));
    }

    pub fn turn_to(&mut self, page: Go, cx: &mut Context<Self>) {
        self.page = page.clone();
        self.cursor = page;
        self.button = None;
        self.put_away(cx);
        self.arrange(false, cx);
        self.reveal();
    }

    /// An open card changes to the next session at once.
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

    #[cfg(test)]
    pub fn has_card(&self) -> bool {
        self.card.is_some()
    }

    pub fn put_away(&mut self, cx: &mut Context<Self>) {
        self.resting = Task::ready(());
        if self.card.take().is_some() {
            cx.notify();
        }
    }

    /// `now` also moves rows below the pointer.
    fn arrange(&mut self, now: bool, cx: &mut Context<Self>) {
        let (current, project) = match &self.page {
            Go::Session(id) => (Some(id.as_str()), None),
            Go::Project(name) => (None, Some(name.as_str())),
            _ => (None, None),
        };
        let mut new = lines(&self.sessions, &self.shared.kept(), current, project, &self.unfolded);
        if self.filling.is_some() && !now {
            new = filling(&self.lines, new, &self.sessions, current);
        } else if self.held.is_some() && !now {
            new = hold(&self.lines, new, &self.sessions, !self.pressed);
        }
        // The card would go with its row.
        if self.hovered.is_some() && !same_places(&self.lines, &new) {
            self.put_away(cx);
        }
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

    pub fn beside(&self, step: isize) -> Option<String> {
        let ids: Vec<&String> = self
            .lines
            .iter()
            .filter_map(|line| if let Line::Session(s, _) = line { Some(&s.id) } else { None })
            .collect();
        let at = ids.iter().position(|id| self.page == Go::Session(id.to_string()))?;
        ids.get(at.checked_add_signed(step)?).map(|id| id.to_string())
    }

    /// How many sessions ask the person, as in the board's column. None while the row is not there.
    fn needs_you(&self) -> Option<usize> {
        let count = needs_you::count(&self.sessions);
        (count > 0 || self.page == Go::NeedsYou).then_some(count)
    }

    fn in_settings(&self) -> bool {
        matches!(self.page, Go::Settings(_))
    }

    fn reveal(&self) {
        if let Some(ix) = self.lines.iter().position(|line| target(line).as_ref() == Some(&self.cursor)) {
            self.list.scroll_to_reveal_item(ix);
        }
    }

    fn move_by(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let mut rows = vec![Go::NewTask, Go::Search, Go::Board];
        rows.extend(self.needs_you().map(|_| Go::NeedsYou));
        if self.in_settings() {
            rows = vec![Go::Back];
            rows.extend(Page::ALL.map(Go::Settings));
        } else {
            rows.extend(self.lines.iter().filter_map(target));
        }
        let at = rows.iter().position(|row| *row == self.cursor).unwrap_or(0);
        if let Some(row) = at.checked_add_signed(step).and_then(|ix| rows.get(ix)) {
            (self.cursor, self.button) = (row.clone(), None);
            self.reveal();
            self.rest(self.chosen().map(|session| session.id.clone()), window, cx);
            cx.notify();
        }
    }

    fn press(&mut self, go: Go, cx: &mut Context<Self>) {
        (self.cursor, self.button) = (go.clone(), None);
        match go {
            Go::More => self.unfolded.projects = !self.unfolded.projects,
            Go::Rest(project) => {
                if !self.unfolded.sessions.remove(&project) {
                    self.unfolded.sessions.insert(project);
                }
            }
            Go::Project(name) => {
                self.shared.kept().fold(&name);
                self.shared.save_kept(cx);
                let within = |id: &String| self.sessions.iter().any(|s| s.id == *id && s.project == name);
                if matches!(&self.page, Go::Session(id) if within(id)) {
                    self.page = Go::Project(name.clone());
                }
                cx.emit(Go::Project(name));
            }
            go => return cx.emit(go),
        }
        self.arrange(true, cx);
        // Folded, the row is above the place where it was.
        self.reveal();
    }

    /// Those that a session began, with the arrow beside it or with the keyboard, which also folds a project.
    fn fold(&mut self, row: Go, cx: &mut Context<Self>) {
        let (Go::Project(what) | Go::Session(what)) = &row else { return };
        self.shared.kept().fold(what);
        self.shared.save_kept(cx);
        (self.cursor, self.button) = (row, None);
        self.arrange(true, cx);
        self.reveal();
    }

    /// Of the row that has the keyboard. None when it has nothing below it.
    fn folded(&self) -> Option<bool> {
        match self.lines.iter().find(|line| target(line).as_ref() == Some(&self.cursor))? {
            Line::Project { name, .. } => Some(self.shared.kept().folded.contains(name)),
            Line::Session(_, Place::Parent { folded, .. }) => Some(*folded),
            _ => None,
        }
    }

    fn chosen(&self) -> Option<&Arc<Session>> {
        self.lines.iter().find_map(|line| {
            if let Line::Session(s, _) = line { Some(s) } else { None }
                .filter(|s| self.cursor == Go::Session(s.id.clone()))
        })
    }

    /// Right unfolds a row and then goes to its buttons, and left goes back and then folds it.
    fn across(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.button.is_none() && self.folded() == Some(step > 0) {
            return self.fold(self.cursor.clone(), cx);
        }
        let done = |line: &Line| matches!(line, Line::Rest { of, open: false, done: Some(_), .. } if self.cursor == Go::Rest(of.clone()));
        let all = match (&self.cursor, self.chosen()) {
            (Go::Project(_), _) => &OF_PROJECT[..],
            (Go::Rest(_), _) if self.lines.iter().any(done) => &[What::ArchiveDone][..],
            (_, Some(session)) => buttons(session),
            _ => return,
        };
        let mut stops = vec![None];
        stops.extend(all.iter().map(|what| Some(*what)));
        let at = stops.iter().position(|stop| *stop == self.button).unwrap_or(0);
        if let Some(stop) = at.checked_add_signed(step).and_then(|ix| stops.get(ix)) {
            self.button = *stop;
            cx.notify();
        }
    }

    fn enter(&mut self, cx: &mut Context<Self>) {
        let id = match &self.cursor {
            Go::Project(name) => Some(project_pin(name)),
            Go::Rest(of) => Some(of.clone()),
            _ => self.chosen().map(|session| session.id.clone()),
        };
        match (self.button, id) {
            (Some(what), Some(id)) => self.ask(id, what, cx),
            _ => self.press(self.cursor.clone(), cx),
        }
    }

    /// The row moves away, so the pointer and the arrow keys have to leave it.
    fn ask(&mut self, id: String, what: What, cx: &mut Context<Self>) {
        (self.hovered, self.button) = (None, None);
        if what == What::Archive && self.cursor == Go::Session(id.clone()) {
            let rows: Vec<Go> = self.lines.iter().filter_map(target).collect();
            let at = rows.iter().position(|row| *row == self.cursor).unwrap_or(0);
            self.cursor = rows.get(at + 1).or(rows.get(at.wrapping_sub(1))).cloned().unwrap_or(Go::Board);
        }
        cx.emit(Asked { id, what, at: None });
    }

    /// Also over the space below the row, or its buttons would go away and come back on the way to the next one.
    fn over(&self, key: &str, window: &Window) -> bool {
        self.hovered.as_deref() == Some(key) && !window.last_input_was_keyboard()
    }

    fn lit(&self, go: &Go, window: &Window) -> bool {
        self.cursor == *go && self.focus.is_focused(window) && window.last_input_was_keyboard()
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = if self.in_settings() {
            let mut rows = vec![
                div()
                    .pb(theme::NEAR)
                    .child(self.action(Go::Back, "Back to app", None, Icon::new(IconName::ArrowLeft), None, window, cx))
                    .into_any_element(),
            ];
            let mut group = "";
            for page in Page::ALL {
                if group != page.group() {
                    group = page.group();
                    let name =
                        h_flex().h(theme::NAV_ROW).px(PAD + px(1.)).text_color(theme::label(cx.theme())).child(group);
                    rows.push(name.when(group != Page::ALL[0].group(), |d| d.mt(theme::NEAR)).into_any_element());
                }
                rows.push(self.action(Go::Settings(page), page.name(), None, page.icon(), None, window, cx));
            }
            rows
        } else {
            vec![
                self.action(Go::NewTask, "New task", Some(&NewTask), Icon::new(IconName::Plus), None, window, cx),
                self.action(Go::Search, "Search", Some(&Search), Icon::new(IconName::Search), None, window, cx),
                self.action(
                    Go::Board,
                    "Board",
                    Some(&ShowBoard),
                    Icon::new(assets::IconName::SquareKanban),
                    None,
                    window,
                    cx,
                ),
            ]
            .into_iter()
            .chain(self.needs_you().map(|count| {
                let icon = Icon::new(IconName::Inbox);
                self.action(Go::NeedsYou, "Needs you", None, icon, Some(count), window, cx)
            }))
            .collect()
        };
        let actions = v_flex()
            .flex_none()
            .w_full()
            .px(theme::CLOSE)
            .pt(theme::TIGHT)
            .pb(theme::CLOSE)
            .gap(px(2.))
            .children(actions);
        let theme = cx.theme();
        let (side, line) = (theme.sidebar, theme.border);
        self.menus.forget();
        let view = v_flex()
            .id("sidebar")
            .child(self.menus.at.clone())
            // Only then, because Enter also presses the buttons at its foot.
            .when(self.focus.is_focused(window), |d| d.key_context("Cards"))
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, window, cx| this.move_by(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Down, window, cx| this.move_by(1, window, cx)))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.across(-1, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.across(1, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.enter(cx)))
            .on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| {
                this.put_away(cx);
                this.menus.show(&cx.entity(), &this.shared, window, cx);
            }))
            // A press opens the session or its menu, and scrolling takes the row away from below the pointer.
            .capture_any_mouse_down(cx.listener(|this, down: &MouseDownEvent, _, cx| {
                this.put_away(cx);
                this.pressed = down.button == MouseButton::Left;
                this.hold(cx);
            }))
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                this.pressed = false;
                this.hold(cx);
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.let_go(cx)))
            .on_mouse_move(cx.listener(|this, moved: &MouseMoveEvent, _, cx| {
                this.pressed &= moved.pressed_button.is_some();
                this.hold(cx);
            }))
            .on_scroll(cx.listener(|this, _, _, cx| this.put_away(cx)))
            .on_hover(cx.listener(|this, pointed: &bool, _, cx| {
                // It also says so when the pointer moves with a button down.
                if !pointed && !this.pressed {
                    this.let_go(cx);
                }
            }))
            .size_full()
            .text_size(theme::BODY)
            .text_color(cx.theme().sidebar_foreground);

        let top = TitleBar::new()
            .window_controls(false)
            .h(theme::HEADER)
            .pl(toggle_at(window, cx) + theme::TOGGLE + theme::CLOSE)
            .bg(side)
            .border_b_0();
        let name =
            h_flex().gap(theme::CLOSE).child(icons::agentmind().with_size(theme::ICON).flex_none()).map(
                |d| match &self.menu {
                    Some(menu) => d.child(in_bar(menu.clone())),
                    None => d.child(div().font_weight(FontWeight::SEMIBOLD).child("AgentMind")),
                },
            );
        let view = view
            .bg(side)
            .border_r_1()
            .border_color(line)
            .child(div().id("sidebar-top").flex_none().w_full().child(top.child(name)))
            .child(actions);
        if self.in_settings() {
            return view;
        }
        let rows = list(self.list.clone(), cx.processor(|this, ix, window, cx| this.line(ix, window, cx))).size_full();
        view.child(
            div()
                .id("projects")
                .role(Role::List)
                .aria_label("Projects")
                .relative()
                .flex_1()
                .min_h_0()
                .child(rows)
                .child(parts::fades(&self.list, side, px(0.)))
                .child(Scrollbar::vertical(&self.list)),
        )
        // Below the list, so that it pushes no row.
        .when_some(self.filling.clone(), |view, words| {
            let quiet = theme::label(cx.theme());
            let line = div().px(PAD + theme::CLOSE).text_size(theme::SMALL).text_color(quiet).child(words.clone());
            view.child(div().id("filling").flex_none().role(Role::Status).aria_label(words).child(line))
        })
        .child(h_flex().flex_none().h(theme::FOOTER).px(theme::CLOSE).child(self.user(cx)))
    }
}
