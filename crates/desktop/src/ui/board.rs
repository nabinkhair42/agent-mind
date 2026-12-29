mod card;

use super::parts::{self};
use super::session_menu::{Asked, Menus};
use super::wishes::{self, Leave, OpenWish};
use super::{Down, Left, Open, OpenSession, Right, Shared, Up, now, panel};
use crate::theme;
use agentmind_desktop::app::Size as Changed;
use agentmind_desktop::board::{COLUMNS, Column, columns, difference, keep_place, older};
use agentmind_desktop::graph::Session;
use agentmind_desktop::words;
use card::{Ends, Marks, finished};
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;

const FINISHED: usize = 3;

pub struct Board {
    shared: Shared,
    focus: FocusHandle,
    sessions: Vec<Arc<Session>>,
    project: Option<String>,
    /// Older sessions are listed too.
    all: bool,
    /// Sessions of other computers are there, so each says on which one it is.
    several: bool,
    /// The local date, to leave it out of today's times.
    today: String,
    columns: [Vec<Arc<Session>>; 4],
    lists: [ListState; 4],
    selected: Option<String>,
    menus: Menus,
    /// The mouse is down. Cards wait to move until it is up, so a click always lands on the card it started on.
    pressed: bool,
    /// How much each session changed, with the time of its last activity when Git was asked.
    sizes: HashMap<String, (i64, Option<Changed>)>,
    /// Sessions that wait for Git, the last one first.
    unmeasured: Vec<Arc<Session>>,
    measuring: Option<Task<()>>,
    sideways: ScrollHandle,
    /// Before the others, while it has something.
    wishes: Entity<wishes::Column>,
    _watch: [Subscription; 3],
}

impl EventEmitter<OpenSession> for Board {}
impl EventEmitter<Asked> for Board {}
impl EventEmitter<OpenWish> for Board {}

impl Focusable for Board {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Board {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wishes = cx.new(|cx| wishes::Column::new(shared.clone(), window, cx));
        let watch = [
            cx.observe(&wishes, |_, _, cx| cx.notify()),
            cx.subscribe(&wishes, |_, _, open: &OpenWish, cx| cx.emit(OpenWish(open.0.clone()))),
            cx.subscribe_in(&wishes, window, |this, _, _: &Leave, window, cx| {
                this.focus.focus(window, cx);
                if this.place().is_none() {
                    this.select_first(cx);
                }
            }),
        ];
        Self {
            shared,
            focus: cx.focus_handle().tab_stop(true),
            sessions: Vec::new(),
            project: None,
            all: false,
            several: false,
            today: String::new(),
            columns: Default::default(),
            lists: std::array::from_fn(|_| ListState::new(0, ListAlignment::Top, theme::CARDS_AHEAD)),
            selected: None,
            menus: Menus::new(cx),
            pressed: false,
            sizes: HashMap::new(),
            unmeasured: Vec::new(),
            measuring: None,
            sideways: ScrollHandle::new(),
            wishes,
            _watch: watch,
        }
    }

    pub fn show(
        &mut self,
        sessions: Vec<Arc<Session>>,
        project: Option<String>,
        today: String,
        cx: &mut Context<Self>,
    ) {
        if self.project != project {
            for list in &self.lists {
                list.scroll_to(ListOffset::default());
            }
        }
        self.wishes.update(cx, |wishes, cx| wishes.turn_to(project.clone(), cx));
        self.several = sessions.iter().any(|s| s.computer.is_some());
        self.sessions = sessions;
        self.project = project;
        self.today = today;
        if !self.pressed {
            self.arrange(cx);
        }
    }

    pub fn has_wishes(&self, cx: &App) -> bool {
        self.wishes.read(cx).is_there(cx)
    }

    pub fn add_wish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sideways.set_offset(Point::default());
        self.wishes.update(cx, |wishes, cx| wishes.add(window, cx));
    }

    fn enter_wishes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_wishes(cx) {
            self.sideways.set_offset(Point::default());
            self.wishes.update(cx, |wishes, cx| wishes.enter(window, cx));
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let new = columns(&self.sessions, self.project.as_deref(), self.all, now());
        for (ix, list) in self.lists.iter().enumerate().filter(|(ix, _)| new[*ix] != self.columns[*ix]) {
            let old = &self.columns[ix];
            let new = &new[ix];
            let top = list.logical_scroll_top();
            let (range, count) = difference(old, new);
            list.splice(range, count);
            // Keeps the size of every card already drawn, and guesses the others for the scrollbar.
            let guess = if ix == FINISHED { theme::FINISHED_ROW } else { theme::CARD_GUESS };
            let _ = list.clone().with_uniform_item_height(guess);
            // A column at its top stays there and shows what is new.
            let at_top = top.item_ix == 0 && top.offset_in_item <= px(0.);
            if let Some(item_ix) = keep_place(old, new, top.item_ix).filter(|_| !at_top) {
                list.scroll_to(ListOffset { item_ix, ..top });
            } else if at_top {
                list.scroll_to(ListOffset::default());
            }
        }
        self.columns = new;
        cx.notify();
    }

    /// Runs after the click that this ends, so the click still finds its card.
    fn released(&mut self, cx: &mut Context<Self>) {
        let board = cx.entity();
        cx.defer(move |cx| {
            board.update(cx, |this, cx| {
                if std::mem::take(&mut this.pressed) {
                    this.arrange(cx);
                }
            })
        });
    }

    fn place(&self) -> Option<(usize, usize)> {
        let id = self.selected.as_ref()?;
        self.columns
            .iter()
            .enumerate()
            .find_map(|(column, cards)| Some((column, cards.iter().position(|s| s.id == *id)?)))
    }

    fn select(&mut self, column: usize, row: usize, cx: &mut Context<Self>) {
        let list = &self.lists[column];
        self.selected = Some(self.columns[column][row].id.clone());
        let view = list.viewport_bounds();
        if !list.bounds_for_item(row).is_some_and(|b| b.top() >= view.top() && b.bottom() <= view.bottom()) {
            list.scroll_to_reveal_item(row);
        }
        // The drawing keeps this within the board.
        let page = self.sideways.bounds().size.width;
        let before = usize::from(self.has_wishes(cx));
        let width = column_width(page, COLUMNS.len() + before);
        let left = (width + theme::COLUMN_GAP) * (column + before) as f32;
        let right = left + width + theme::PAGE * 2.;
        let from = (-self.sideways.offset().x).min(left).max(right - page);
        self.sideways.set_offset(point(-from, px(0.)));
        cx.notify();
    }

    fn select_first(&mut self, cx: &mut Context<Self>) {
        if let Some(column) = self.columns.iter().position(|c| !c.is_empty()) {
            self.select(column, 0, cx);
        }
    }

    fn along(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some((column, row)) = self.place() else { return self.select_first(cx) };
        if let Some(row) = row.checked_add_signed(step).filter(|r| *r < self.columns[column].len()) {
            self.select(column, row, cx);
        }
    }

    fn across(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((from, row)) = self.place() else {
            return if step < 0 { self.enter_wishes(window, cx) } else { self.select_first(cx) };
        };
        let top = |column: usize, row| self.lists[column].bounds_for_item(row).map(|b| b.top());
        let here = top(from, row).unwrap_or_default();
        let mut next = from.checked_add_signed(step);
        while let Some(column) = next.filter(|c| *c < COLUMNS.len()) {
            let away = |row: &usize| top(column, *row).map(|t| (t - here).abs());
            if !self.columns[column].is_empty() {
                let near = (0..self.columns[column].len())
                    .filter(|r| away(r).is_some())
                    .min_by(|a, b| away(a).partial_cmp(&away(b)).expect("a distance is a number"));
                return self.select(column, near.unwrap_or(0), cx);
            }
            next = column.checked_add_signed(step);
        }
        if step < 0 {
            self.enter_wishes(window, cx);
        }
    }

    // shortcut: asks again only after the session did something, watch the folder if edits by hand must count at once.
    fn measure(&mut self, session: &Arc<Session>, cx: &mut Context<Self>) {
        if session.folder.is_none() || self.sizes.get(&session.id).is_some_and(|(at, _)| *at == session.at) {
            return;
        }
        let before = self.sizes.get(&session.id).and_then(|(_, size)| *size);
        self.sizes.insert(session.id.clone(), (session.at, before));
        self.unmeasured.push(session.clone());
        if self.measuring.is_some() {
            return;
        }
        let backend = self.shared.backend.clone();
        self.measuring = Some(cx.spawn(async move |this, cx| {
            while let Ok(Some(session)) = this.update(cx, |this, _| this.unmeasured.pop()) {
                let (backend, asked) = (backend.clone(), session.clone());
                let size = cx.background_spawn(async move { backend.size(&asked.id) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.sizes.insert(session.id.clone(), (session.at, size));
                    cx.notify();
                });
            }
            let _ = this.update(cx, |this, _| this.measuring = None);
        }));
    }

    fn column(&self, ix: usize, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let column = COLUMNS[ix];
        let count = self.columns[ix].len();
        let older = ix == FINISHED && older(&self.sessions, self.project.as_deref(), now());
        let theme = cx.theme();
        let cards =
            list(self.lists[ix].clone(), cx.processor(move |this, row, window, cx| this.row(ix, row, window, cx)))
                .size_full();
        let (ground, round) =
            if ix == FINISHED { (theme.popover, theme::SURFACE_RADIUS) } else { (theme.background, px(0.)) };
        let scrolled = div().relative().size_full().child(cards);
        let scrolled =
            scrolled.child(parts::fades(&self.lists[ix], ground, round)).child(Scrollbar::vertical(&self.lists[ix]));
        v_flex()
            .id(("column", ix))
            .role(Role::List)
            .aria_label(format!("{}, {count}", column.name()))
            .flex_1()
            .min_w(width)
            .h_full()
            .child(
                h_flex()
                    .flex_none()
                    .h(theme::COLUMN_HEADER)
                    .pt(theme::TIGHT)
                    .px(theme::TIGHT)
                    .gap(theme::CLOSE)
                    .text_size(theme::BODY)
                    .child(div().font_weight(FontWeight::MEDIUM).child(column.name()))
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .font_features(theme::numbers())
                            .child(words::number(count)),
                    ),
            )
            .child(if ix == FINISHED && (count > 0 || older) {
                let rows = if count > 0 { theme::FINISHED_ROW * count as f32 + theme::TIGHT * 2. } else { px(0.) };
                let surface = (count > 0).then(|| panel::surface(cx).flex_1().min_h_0().child(scrolled));
                let button = older.then(|| {
                    let button =
                        parts::quiet("older", if self.all { "Only the last 7 days" } else { "Older sessions" })
                            .w_full()
                            .h(theme::NAV_ROW)
                            .text_color(theme.muted_foreground);
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.all ^= true;
                        this.arrange(cx);
                        let item_ix = if this.all { count.saturating_sub(1) } else { 0 };
                        this.lists[FINISHED].scroll_to(ListOffset { item_ix, ..ListOffset::default() });
                    }))
                });
                let high = rows + if older { theme::NAV_ROW } else { px(0.) };
                div()
                    .flex_1()
                    .min_h_0()
                    .pb(theme::PAGE)
                    .child(panel::tray(cx).h(high).max_h_full().children(surface).children(button))
                    .into_any_element()
            } else {
                div().flex_1().min_h_0().child(scrolled).into_any_element()
            })
    }

    fn row(&mut self, column: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let session = self.columns[column][row].clone();
        let selected = self.selected.as_ref() == Some(&session.id) && self.focus.is_focused(window);
        let marks = Marks { unread: self.shared.kept().unread.contains(&session.id), selected };
        let id = session.id.clone();
        let click = cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.selected = Some(id.clone());
            cx.emit(OpenSession { id: id.clone(), hit: None });
        });
        if column == FINISHED {
            let ends = Ends { first: row == 0, last: row + 1 == self.columns[column].len() };
            let row =
                finished(&session, self.place_name(&session), self.device(&session), marks, ends, cx).on_click(click);
            return self.with_menu(row, &session, selected, cx);
        }
        if COLUMNS[column] == Column::Ready && session.latest.files > 0 {
            self.measure(&session, cx);
        }
        let card = self.card(&session, COLUMNS[column], marks, cx).on_click(click);
        div().w_full().pb(theme::NEAR).child(self.with_menu(card, &session, selected, cx)).into_any_element()
    }
}

fn quiet(text: String, cx: &App) -> Div {
    div()
        .flex_none()
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .font_features(theme::numbers())
        .child(text)
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wishes = self.has_wishes(cx).then(|| self.wishes.clone());
        let count = COLUMNS.len() + usize::from(wishes.is_some());
        let width = column_width(self.shared.page_width(window), count);
        self.menus.forget();
        div()
            .id("board")
            .child(self.menus.at.clone())
            // Only then, because Enter also presses the buttons on the board.
            .when(self.focus.is_focused(window), |d| d.key_context("Cards"))
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.along(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.along(1, cx)))
            .on_action(cx.listener(|this, _: &Left, window, cx| this.across(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Right, window, cx| this.across(1, window, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| {
                if let Some(id) = this.selected.clone().filter(|_| this.place().is_some()) {
                    cx.emit(OpenSession { id, hit: None });
                }
            }))
            .on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| {
                this.menus.show(&cx.entity(), &this.shared, window, cx)
            }))
            .capture_any_mouse_down(
                cx.listener(|this, event: &MouseDownEvent, _, _| this.pressed = event.button == MouseButton::Left),
            )
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| this.released(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.released(cx)))
            .size_full()
            .overflow_x_scroll()
            .track_scroll(&self.sideways)
            .child(
                div()
                    .flex()
                    .items_stretch()
                    .h_full()
                    .min_w(width * count as f32 + theme::COLUMN_GAP * (count - 1) as f32 + theme::PAGE * 2.)
                    .px(theme::PAGE)
                    .gap(theme::COLUMN_GAP)
                    .children(wishes.map(|wishes| div().flex_1().min_w(width).h_full().child(wishes)))
                    .children((0..COLUMNS.len()).map(|ix| self.column(ix, width, cx))),
            )
    }
}

/// Where they do not all fit, a piece of the next one always shows.
fn column_width(page: Pixels, count: usize) -> Pixels {
    let count = count as f32;
    let (step, room) = (theme::COLUMN_WIDTH + theme::COLUMN_GAP, page - theme::PAGE);
    // A column that is hardly cut off looks like a whole one, so it counts as one.
    let whole = ((room + theme::COLUMN_GAP + theme::PEEK) / step).floor();
    if whole >= count {
        return ((room - theme::PAGE - theme::COLUMN_GAP * (count - 1.)) / count).floor().min(theme::COLUMN_WIDTH);
    }
    if room - step * whole >= theme::PEEK {
        theme::COLUMN_WIDTH
    } else {
        ((room - theme::PEEK) / whole - theme::COLUMN_GAP).floor()
    }
}

pub fn loading(shared: &Shared, window: &mut Window, cx: &mut App) -> AnyElement {
    let width = column_width(shared.page_width(window), COLUMNS.len());
    let shape = parts::shape("board", window, cx, |cx| shape(width, cx).into_any_element());
    div()
        .id("loading")
        .role(Role::Status)
        .aria_label("Reading your sessions")
        .size_full()
        .child(shape)
        .into_any_element()
}

fn shape(width: Pixels, cx: &App) -> Div {
    h_flex().size_full().items_start().overflow_hidden().px(theme::PAGE).gap(theme::COLUMN_GAP).children(COLUMNS.map(
        |column| {
            v_flex()
                .flex_1()
                .min_w(width)
                .child(
                    h_flex()
                        .h(theme::COLUMN_HEADER)
                        .pt(theme::TIGHT)
                        .px(theme::TIGHT)
                        .text_size(theme::BODY)
                        .font_weight(FontWeight::MEDIUM)
                        .child(column.name()),
                )
                .child(
                    v_flex()
                        .gap(theme::NEAR)
                        .children((0..2).map(|_| parts::block(theme::CARD_GUESS, theme::TRAY_RADIUS, cx))),
                )
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn enter_opens_no_session_that_is_not_on_the_board(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-board-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
        });
        let (board, cx) = cx.add_window_view(|window, cx| Board::new(shared, window, cx));
        let opened = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = opened.clone();
        cx.update(|_, cx| cx.subscribe(&board, move |_, _: &OpenSession, _| count.set(count.get() + 1)).detach());
        let mut enter = |project: &str| {
            board.update_in(cx, |board, window, cx| {
                let one = Session { id: "session:a".into(), project: "shop".into(), at: now(), ..Session::default() };
                board.show(vec![Arc::new(one)], Some(project.into()), String::new(), cx);
                board.selected = Some("session:a".into());
                board.focus.focus(window, cx);
            });
            cx.run_until_parked();
            cx.dispatch_action(Open);
            opened.replace(0)
        };
        assert_eq!([enter("shop"), enter("blog")], [1, 0]);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_board_shows_that_it_goes_on() {
        for (page, count) in (560..1700).flat_map(|page| [4, 5].map(|count| (px(page as f32), count))) {
            let width = column_width(page, count);
            assert!(width >= px(210.) && width <= theme::COLUMN_WIDTH, "{width} on {page}");
            if width * count as f32 + theme::COLUMN_GAP * (count - 1) as f32 + theme::PAGE * 2. > page {
                let piece = (page - theme::PAGE) % (width + theme::COLUMN_GAP);
                assert!(piece >= theme::PEEK && piece <= width - theme::PEEK, "{piece} of {width} on {page}");
            }
        }
    }
}
