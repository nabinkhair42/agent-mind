//! The first screen: every session as a panel, in one column for each state.

use super::icons::{self, mark};
use super::parts::{self, Tone, sign};
use super::preview::here;
use super::session_menu::{self, Asked, What};
use super::{Down, Left, Open, OpenSession, Right, Shared, Up, folded, now, panel, secret};
use crate::theme;
use agentmind_desktop::app::Size as Changed;
use agentmind_desktop::board::{COLUMNS, Column, columns, difference, keep_place, older};
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::words;
use gpui_kit::component::menu::{ContextMenuExt as _, ShowContextMenu};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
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
    /// In the selected card.
    chosen: FocusHandle,
    /// The mouse is down. Cards wait to move until it is up, so a click always lands on the card it started on.
    pressed: bool,
    /// How much each session changed, with the time of its last activity when Git was asked.
    sizes: HashMap<String, (i64, Option<Changed>)>,
    /// Sessions that wait for Git, the last one first.
    unmeasured: Vec<Arc<Session>>,
    measuring: Option<Task<()>>,
    /// How far the board is scrolled to the side, where its columns do not all fit.
    sideways: ScrollHandle,
}

impl EventEmitter<OpenSession> for Board {}
impl EventEmitter<Asked> for Board {}

impl Focusable for Board {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Board {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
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
            chosen: cx.focus_handle(),
            pressed: false,
            sizes: HashMap::new(),
            unmeasured: Vec::new(),
            measuring: None,
            sideways: ScrollHandle::new(),
        }
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, project: Option<String>, today: String, cx: &mut Context<Self>) {
        if self.project != project {
            for list in &self.lists {
                list.scroll_to(ListOffset::default());
            }
        }
        self.several = sessions.iter().any(|s| s.computer.is_some());
        (self.sessions, self.project, self.today) = (sessions, project, today);
        if !self.pressed {
            self.arrange(cx);
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let new = columns(&self.sessions, self.project.as_deref(), self.all, now());
        for (ix, list) in self.lists.iter().enumerate().filter(|(ix, _)| new[*ix] != self.columns[*ix]) {
            let (old, new, top) = (&self.columns[ix], &new[ix], list.logical_scroll_top());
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

    /// The column and row of the selected session.
    fn place(&self) -> Option<(usize, usize)> {
        let id = self.selected.as_ref()?;
        self.columns.iter().enumerate().find_map(|(column, cards)| Some((column, cards.iter().position(|s| s.id == *id)?)))
    }

    fn select(&mut self, column: usize, row: usize, cx: &mut Context<Self>) {
        let list = &self.lists[column];
        self.selected = Some(self.columns[column][row].id.clone());
        let view = list.viewport_bounds();
        if !list.bounds_for_item(row).is_some_and(|b| b.top() >= view.top() && b.bottom() <= view.bottom()) {
            list.scroll_to_reveal_item(row);
        }
        // The whole column, with the space beside it. The drawing keeps this within the board.
        let page = self.sideways.bounds().size.width;
        let width = column_width(page);
        let left = (width + theme::COLUMN_GAP) * column as f32;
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

    /// To the card beside this one, in the next column that has any.
    fn across(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some((from, row)) = self.place() else { return self.select_first(cx) };
        let top = |column: usize, row| self.lists[column].bounds_for_item(row).map(|b| b.top());
        let here = top(from, row).unwrap_or_default();
        let mut next = from.checked_add_signed(step);
        while let Some(column) = next.filter(|c| *c < COLUMNS.len()) {
            let away = |row: &usize| top(column, *row).map(|t| (t - here).abs());
            if !self.columns[column].is_empty() {
                let near = (0..self.columns[column].len()).filter(|r| away(r).is_some()).min_by(|a, b| away(a).partial_cmp(&away(b)).unwrap());
                return self.select(column, near.unwrap_or(0), cx);
            }
            next = column.checked_add_signed(step);
        }
    }

    /// The computer of a session, and whether it is this one.
    fn device(&self, session: &Session) -> Option<(bool, SharedString)> {
        match words::computer(session) {
            Some(name) => Some((false, name.to_string().into())),
            None => self.several.then(|| (true, here(&self.shared).into())),
        }
    }

    /// What a card says beside the agent's mark. On the board of one project its name would be on every card.
    fn place_name(&self, session: &Session) -> String {
        let agent = words::agent(session.agent).filter(|_| self.project.is_some());
        agent.unwrap_or_else(|| words::project(&session.project)).into()
    }

    /// Asks Git about the cards that were drawn, one after the other, away from the window's thread.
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
        let (column, count, older) = (COLUMNS[ix], self.columns[ix].len(), ix == FINISHED && older(&self.sessions, self.project.as_deref(), now()));
        let theme = cx.theme();
        let cards = list(self.lists[ix].clone(), cx.processor(move |this, row, window, cx| this.row(ix, row, window, cx))).size_full();
        let scrolled = div().relative().size_full().child(cards).child(Scrollbar::vertical(&self.lists[ix]));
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
                    .child(div().text_color(theme.muted_foreground).font_features(theme::numbers()).child(words::number(count))),
            )
            .child(if ix == FINISHED && (count > 0 || older) {
                // As high as its rows, until the column ends.
                let rows = if count > 0 { theme::FINISHED_ROW * count as f32 + theme::TIGHT * 2. } else { px(0.) };
                let surface = (count > 0).then(|| panel::surface(cx).flex_1().min_h_0().child(scrolled));
                let button = older.then(|| {
                    let button = parts::quiet("older", if self.all { "Only the last 7 days" } else { "Older sessions" }).w_full().h(theme::NAV_ROW).text_color(theme.muted_foreground);
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.all ^= true;
                        this.arrange(cx);
                        // The first of the older ones, or the top again.
                        let item_ix = if this.all { count.saturating_sub(1) } else { 0 };
                        this.lists[FINISHED].scroll_to(ListOffset { item_ix, ..ListOffset::default() });
                    }))
                });
                let high = rows + if older { theme::NAV_ROW } else { px(0.) };
                div().flex_1().min_h_0().pb(theme::PAGE).child(panel::tray(cx).h(high).max_h_full().children(surface).children(button)).into_any_element()
            } else {
                div().flex_1().min_h_0().child(scrolled).into_any_element()
            })
    }

    fn row(&mut self, column: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let session = self.columns[column][row].clone();
        let selected = self.selected.as_ref() == Some(&session.id) && self.focus.is_focused(window);
        let unread = self.shared.kept().unread.contains(&session.id);
        let id = session.id.clone();
        let click = cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.selected = Some(id.clone());
            cx.emit(OpenSession { id: id.clone(), hit: None });
        });
        if column == FINISHED {
            let (first, last) = (row == 0, row + 1 == self.columns[column].len());
            let row = finished(&session, (self.place_name(&session), self.device(&session)), unread, selected, first, last, cx).on_click(click);
            return self.with_menu(row, &session, selected, cx);
        }
        if COLUMNS[column] == Column::Ready && session.latest.files > 0 {
            self.measure(&session, cx);
        }
        let card = self.card(&session, COLUMNS[column], unread, selected, cx).on_click(click);
        div().w_full().pb(theme::NEAR).child(self.with_menu(card, &session, selected, cx)).into_any_element()
    }

    fn card(&self, session: &Session, column: Column, unread: bool, selected: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let size = self.sizes.get(&session.id).and_then(|(_, size)| *size);
        let credit = words::out_of_credit(session, &self.today);
        let next = credit.as_ref().and_then(|_| self.shared.next_agent(session)).map(|_| self.hand_over(session, cx));
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let latest = &session.latest;
        let followup = session.followup.as_deref().unwrap_or_default();
        let small = || h_flex().px(theme::NEAR).gap(theme::CLOSE).text_size(theme::SMALL).line_height(px(16.)).text_color(quiet);

        let (said, lines, color) = match column {
            Column::NeedsYou if session.needs_you.is_none() => (followup, 3, theme.foreground),
            Column::NeedsYou => (latest.ask.as_deref().unwrap_or(&latest.line), 3, theme.foreground),
            _ => (latest.line.as_str(), 2, quiet),
        };
        // The session itself waits, and only its agents work.
        let waits = column == Column::Working && session.state != State::Working;
        let doing = latest.file.as_deref().filter(|_| column == Column::Working && !waits).map(words::short_path);
        let ring = || sign(Tone::Busy, cx);
        let agents = words::agents_working(session);
        let broke = words::broke(session).then_some(words::BROKE);
        let line = agents.clone().map(|agents| {
            let icon = Icon::new(assets::IconName::Bot).with_size(theme::SMALL).text_color(quiet);
            let icon = if waits { ring() } else { div().flex_none().child(icon).into_any_element() };
            h_flex().mt(theme::TIGHT).gap(theme::CLOSE).text_color(quiet).child(icon).child(div().min_w_0().truncate().child(agents))
        });
        let body = if column == Column::Working && !waits {
            let what = match &doing {
                Some(file) => h_flex()
                    .min_w_0()
                    .gap(theme::TIGHT)
                    .child(div().flex_none().text_color(quiet).child("Edited"))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(theme::SMALL)
                            .child(agentmind_desktop::app::shown_path(file)),
                    )
                    .into_any_element(),
                None => div().min_w_0().flex_1().text_color(quiet).child(secret::line("doing", said, cx)).into_any_element(),
            };
            h_flex().mt(theme::CLOSE).gap(theme::CLOSE).child(ring()).child(what).into_any_element()
        } else {
            div().mt(theme::TIGHT).text_color(color).child(secret::lines("said", said, lines, cx)).into_any_element()
        };

        let footer = match column {
            Column::NeedsYou => words::asks(session).map(|asks| {
                let tone = Tone::of(session);
                small().child(sign(tone, cx)).child(div().min_w_0().truncate().text_color(tone.color(theme)).child(asks.to_string()))
            }),
            _ if let Some(why) = credit.as_deref().or(broke) => {
                let count = (session.queued > 0).then(|| div().flex_none().child(waiting(session)));
                let words = div().min_w_0().flex_1().truncate().child(why.to_string());
                Some(small().children(broke.map(|_| sign(Tone::Bad, cx))).child(words.when(broke.is_some(), |d| d.text_color(theme::danger(theme)))).children(count))
            }
            _ if !followup.is_empty() => Some(
                small()
                    .child(Icon::new(assets::IconName::CornerDownRight).with_size(theme::SMALL_ICON).flex_none())
                    .child(div().min_w_0().flex_1().child(secret::line("followup", followup, cx)))
                    .when(session.queued > 1, |d| d.child(div().flex_none().font_features(theme::numbers()).child(format!("+{}", session.queued - 1)))),
            ),
            // The number of files is known at once. The lines join it later, in the same row.
            Column::Ready if latest.files > 0 => {
                let size = size.unwrap_or(Changed { files: latest.files, added: 0, removed: 0 });
                Some(small().child(panel::size(size.files, size.added, size.removed, cx)))
            }
            _ => None,
        };

        let title = SharedString::from(session.title.clone());
        // Inside the card, because the column cuts off what is beside it.
        let ring = || div().absolute().inset_0().rounded(theme::TRAY_RADIUS).border_2().border_color(theme.ring);
        let asks = words::asks(session).unwrap_or_default();
        let device = self.device(session);
        pressable(session, &[doing.as_deref().unwrap_or(said), &agents.unwrap_or_default(), asks, credit.as_deref().or(broke).unwrap_or_default(), if unread { "Unread" } else { "" }]).child(
            panel::tray(cx)
                .relative()
                .group_hover("card", |d| d.bg(theme.muted.blend(theme.list_hover)))
                .child(
                    small()
                        .pt(px(5.))
                        .pb(px(7.))
                        .child(mark(session.agent, cx))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(6.))
                                .child(name_of(self.place_name(session), device.is_some()))
                                .children(icons::worktree(session, cx))
                                .children(device.map(|device| computer(device, cx))),
                        )
                        .children(unread.then(|| new(cx)))
                        .child(div().flex_none().font_features(theme::numbers()).child(words::ago(session.at, now()))),
                )
                .child(
                    panel::surface(cx)
                        .group_hover("card", |d| d.bg(theme.popover.blend(theme.list_hover)))
                        .p(theme::NEAR)
                        .text_size(theme::BODY)
                        .line_height(px(20.))
                        .child(
                            div()
                                .id("title")
                                .font_weight(FontWeight::MEDIUM)
                                .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                                .child(secret::lines("title", &session.title, 2, cx)),
                        )
                        .child(body)
                        .children(line),
                )
                .children(footer.map(|f| f.pt(px(7.)).pb(theme::TIGHT)))
                .children(next)
                .when(selected, |d| d.child(ring())),
        )
    }

    /// The way out of used-up credit, in words as quiet as those above it. The menu of the card has it too.
    fn hand_over(&self, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let (id, quiet) = (session.id.clone(), cx.theme().muted_foreground);
        let (name, _) = session_menu::face(What::HandOver, &id, &self.shared);
        let button = parts::quiet("hand-over", name).xsmall().h(px(20.)).px(theme::TIGHT).rounded(theme::MENU_ROW_RADIUS).text_color(quiet);
        let button = button.on_click(cx.listener(move |_, _, _, cx| cx.emit(Asked { id: id.clone(), what: What::HandOver, at: None })));
        // A click here is not one on the card.
        let button = div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(button);
        // Its words begin where those above them do. A line of its own, because a card has no room for both in one.
        h_flex().px(theme::NEAR - theme::TIGHT).pb(theme::TIGHT).child(button).into_any_element()
    }

    fn with_menu(&self, card: Stateful<Div>, session: &Arc<Session>, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let (board, session, shared) = (cx.entity(), session.clone(), self.shared.clone());
        let card = card.when(selected, |d| d.child(session_menu::chosen(&self.chosen)));
        session_menu::letters(card, &board, &session).test_support().context_menu(move |menu, window, cx| session_menu::menu(menu, &board, &session, &shared, window, cx)).into_any_element()
    }
}

/// What both kinds of card share: the name for screen readers, and that it can be clicked.
fn pressable(session: &Session, more: &[&str]) -> Stateful<Div> {
    let ago = words::ago(session.at, now());
    let mut label = vec![session.title.as_str(), words::project(&session.project), &ago];
    label.extend(words::agent(session.agent));
    label.extend(words::computer(session));
    let worktree = words::worktree(session);
    label.extend(worktree.as_deref());
    label.extend(more);
    label.retain(|part| !part.is_empty());
    div()
        .id(ElementId::Name(session.id.clone().into()))
        .role(Role::Button)
        .aria_label(label.join(", "))
        .w_full()
        .group("card")
        .cursor_pointer()
}

/// The project keeps its room; the computer beside it is cut first.
fn name_of(place: String, shares: bool) -> Div {
    div().min_w_0().when(shares, |d| d.flex_none().max_w(relative(0.7))).truncate().child(place)
}

fn computer((here, name): (bool, SharedString), cx: &App) -> impl IntoElement + use<> {
    let icon = icons::computer(here).with_size(px(13.)).text_color(cx.theme().muted_foreground);
    h_flex().min_w_0().gap(theme::TIGHT).child(icon.flex_none()).child(div().min_w_0().truncate().child(name))
}

fn finished(session: &Session, (place, device): (String, Option<(bool, SharedString)>), unread: bool, selected: bool, first: bool, last: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let commits = match session.latest.commits {
        // Nobody else says that it waits for a session that is closed or offline.
        _ if session.queued > 0 => waiting(session),
        _ if words::broke(session) => words::BROKE.into(),
        0 => String::new(),
        n => words::count(n, "commit"),
    };
    let follow_ups = if session.queued > 0 { "Follow-ups" } else { "" };
    pressable(session, &[follow_ups, &commits, if unread { "Unread" } else { "" }])
        .h(theme::FINISHED_ROW)
        .relative()
        .px(theme::NEAR)
        .flex()
        .pt(px(9.))
        .gap(theme::CLOSE)
        // The first and the last row follow the corners of the surface, which does not cut them off.
        .when(first, |d| d.rounded_t(theme::SURFACE_RADIUS))
        .when(last, |d| d.rounded_b(theme::SURFACE_RADIUS))
        .when(!last, |d| d.border_b_1().border_color(theme.sidebar_accent))
        .hover(|d| d.bg(theme.list_hover))
        .when(selected, |d| d.child(div().absolute().inset_0().rounded(theme::SURFACE_RADIUS).border_2().border_color(theme.ring)))
        .child(div().pt(theme::TIGHT).child(mark(session.agent, cx)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap(theme::CLOSE)
                        .text_size(theme::BODY)
                        .line_height(px(20.))
                        .child(div().flex_1().min_w_0().child(secret::line("title", &session.title, cx)))
                        .children(unread.then(|| new(cx)))
                        .child(quiet(words::ago(session.at, now()), cx)),
                )
                .child(
                    h_flex()
                        .gap(px(6.))
                        .text_size(theme::SMALL)
                        .line_height(px(16.))
                        .text_color(theme.muted_foreground)
                        // Together they take what the commits leave, so a long name is cut and nothing goes past the edge.
                        .child(h_flex().flex_1().min_w_0().gap(px(6.)).child(name_of(place, device.is_some())).children(icons::worktree(session, cx)).children(device.map(|device| computer(device, cx))))
                        .child(quiet(commits, cx).when(words::broke(session), |d| d.text_color(theme::danger(theme)))),
                ),
        )
}

fn waiting(session: &Session) -> String {
    format!("{} waiting", words::number(session.queued))
}

/// The dot has its word beside it only under the pointer; a card has no room for more.
fn new(cx: &App) -> Stateful<Div> {
    div().flex_none().id("unread").child(sign(Tone::You, cx)).tooltip(|window, cx| Tooltip::new("Unread").build(window, cx))
}

fn quiet(text: String, cx: &App) -> Div {
    div().flex_none().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).font_features(theme::numbers()).child(text)
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = column_width(page_width(&self.shared, window));
        div()
            .id("board")
            .key_context("Cards")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.along(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.along(1, cx)))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.across(-1, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.across(1, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| {
                if let Some(id) = this.selected.clone() {
                    cx.emit(OpenSession { id, hit: None });
                }
            }))
            .on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| this.chosen.dispatch_action(&ShowContextMenu, window, cx)))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| this.pressed = event.button == MouseButton::Left))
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
                    .min_w(width * 4. + theme::COLUMN_GAP * 3. + theme::PAGE * 2.)
                    .px(theme::PAGE)
                    .gap(theme::COLUMN_GAP)
                    .children((0..COLUMNS.len()).map(|ix| self.column(ix, width, cx))),
            )
    }
}

fn page_width(shared: &Shared, window: &Window) -> Pixels {
    window.viewport_size().width - if folded(shared, window) { px(0.) } else { theme::SIDEBAR }
}

/// The least width of a column on a page this wide. Where they do not all fit, a piece of the next one always shows.
fn column_width(page: Pixels) -> Pixels {
    let (step, room) = (theme::COLUMN_WIDTH + theme::COLUMN_GAP, page - theme::PAGE);
    // A column that is hardly cut off looks like a whole one, so it counts as one.
    let whole = ((room + theme::COLUMN_GAP + theme::PEEK) / step).floor();
    if whole >= 4. {
        return ((room - theme::PAGE - theme::COLUMN_GAP * 3.) / 4.).floor().min(theme::COLUMN_WIDTH);
    }
    if room - step * whole >= theme::PEEK { theme::COLUMN_WIDTH } else { ((room - theme::PEEK) / whole - theme::COLUMN_GAP).floor() }
}

/// The board's own shape while the first reading takes place.
pub fn loading(shared: &Shared, window: &mut Window, cx: &mut App) -> AnyElement {
    let width = column_width(page_width(shared, window));
    let shape = parts::shape("board", window, cx, |cx| shape(width, cx).into_any_element());
    div().id("loading").role(Role::Status).aria_label("Reading your sessions").size_full().child(shape).into_any_element()
}

fn shape(width: Pixels, cx: &App) -> Div {
    h_flex()
        .size_full()
        .items_start()
        .overflow_hidden()
        .px(theme::PAGE)
        .gap(theme::COLUMN_GAP)
        .children(COLUMNS.map(|column| {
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
                .child(v_flex().gap(theme::NEAR).children((0..2).map(|_| parts::block(theme::CARD_GUESS, theme::TRAY_RADIUS, cx))))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn the_board_shows_that_it_goes_on() {
        for page in (560..1400).map(|page| px(page as f32)) {
            let width = column_width(page);
            assert!(width >= px(210.) && width <= theme::COLUMN_WIDTH, "{width} on {page}");
            if width * 4. + theme::COLUMN_GAP * 3. + theme::PAGE * 2. > page {
                let piece = (page - theme::PAGE) % (width + theme::COLUMN_GAP);
                assert!(piece >= theme::PEEK && piece <= width - theme::PEEK, "{piece} of {width} on {page}");
            }
        }
    }
}
