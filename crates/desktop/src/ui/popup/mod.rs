//! The menu of the whole window, after Tallwatch's: a raised card on a grey tray, and one light that slides from row to
//! row. The kit's own menu cannot look like that. It can also neither choose nor mark a row that opens another menu, and
//! closes that menu when the pointer crosses the next row on its way to it.

mod opens;

use super::{icons, panel, parts};
use crate::theme;
use gpui_kit::accesskit::Toggled;
use gpui_kit::base::actions::{Cancel, Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::base::{POPUP_PRIORITY, layer_priority};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
pub use opens::{At, Opener, Opens};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer may rest on another row while it is on its way to the menu beside.
const REST: Duration = Duration::from_millis(250);

/// From the edge of a menu to its rows. A menu begins that far before its button, so the icons in it stand in one line with
/// the one on the button.
pub const INSET: Pixels = px(10.);
/// The corners of a row, of the card and of the tray share one center.
pub const ROW_RADIUS: Pixels = px(5.);

pub type Take = Rc<dyn Fn(&mut Window, &mut App)>;
type Rows<T> = Rc<dyn Fn(&Entity<T>, &mut App) -> Vec<Row>>;

#[derive(Clone)]
pub enum Row {
    Item(Item),
    /// Words that cannot be chosen.
    Line(SharedString),
    /// Such words while something is looked for.
    Soon(SharedString),
    Rule,
}

#[derive(Clone, Default)]
pub struct Item {
    pub name: SharedString,
    pub icon: Option<Box<Icon>>,
    /// Quiet words at its end.
    pub note: Option<SharedString>,
    /// The shortcut that does the same, at its end.
    pub keys: Option<Keystroke>,
    /// What it means, in one quiet line below its name.
    pub about: Option<SharedString>,
    /// The key that takes it while the menu is open. It stands at the end when there is nothing else.
    pub letter: Option<&'static str>,
    /// It is what holds now.
    pub now: bool,
    /// It is not possible now. The note or the line below its name says why.
    pub off: bool,
    /// It takes something away for good, so it is red.
    pub loses: bool,
    /// The menu goes on after it, because it changes the rows below.
    pub stays: bool,
    pub take: Option<Take>,
    /// The menu beside it.
    pub beside: Vec<Row>,
}

impl Item {
    pub fn new(
        name: impl Into<SharedString>,
        icon: impl Into<Icon>,
        take: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { name: name.into(), icon: Some(Box::new(icon.into())), take: Some(Rc::new(take)), ..Self::default() }
    }

    /// Does what this action does, and shows its keys.
    pub fn of(name: &'static str, icon: impl Into<Icon>, action: impl Action + Clone, cx: &App) -> Self {
        Self {
            keys: parts::keys(&action, cx),
            ..Self::new(name, icon, move |window, cx| window.dispatch_action(Box::new(action.clone()), cx))
        }
    }
}

impl Row {
    pub fn item(&self) -> Option<&Item> {
        match self {
            Self::Item(item) => Some(item),
            _ => None,
        }
    }

    /// Whether the light can stand on it.
    fn can(&self) -> bool {
        self.item().is_some_and(|item| !item.off)
    }
}

/// What the rows of one open list have in common.
#[derive(Clone, Copy)]
struct List {
    level: usize,
    /// One of them opens a list beside it, so the others leave room for its arrow.
    chevrons: bool,
    /// The light is known to stand behind the lit one.
    lamp: bool,
}

pub struct Menu {
    name: &'static str,
    rows: Vec<Row>,
    /// The least and the most that the first one is wide.
    wide: [Pixels; 2],
    /// One for each menu that is open, from the first one on: the row that is lit in it.
    lit: Vec<Option<usize>>,
    /// Where each of them stands, and how far it is scrolled.
    panels: Vec<Bounds<Pixels>>,
    scrolls: Vec<ScrollHandle>,
    /// The least height of the first one. While something is looked for it does not shrink, so no row moves away from the pointer.
    high: Pixels,
    focus: FocusHandle,
    /// The last places of the pointer.
    trail: VecDeque<Point<Pixels>>,
    later: Task<()>,
    _watch: Subscription,
}

impl EventEmitter<DismissEvent> for Menu {}

impl Menu {
    /// It has the keyboard. `rows` is asked again whenever the owner changes, as when a list came meanwhile. Not inside an
    /// update of the owner when `rows` reads it.
    fn new<T: 'static>(
        name: &'static str,
        wide: [Pixels; 2],
        owner: &Entity<T>,
        rows: Rows<T>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let all = rows(owner, cx);
        let menu = cx.new(|cx| {
            let first = all.iter().position(|row| row.item().is_some_and(|item| item.now && !item.beside.is_empty()));
            let watch = cx.observe(owner, move |this: &mut Self, owner, cx| {
                let all = rows(&owner, cx);
                this.set(all, cx);
            });
            Self {
                name,
                rows: all,
                wide,
                lit: vec![first],
                panels: Vec::new(),
                scrolls: Vec::new(),
                high: px(0.),
                focus: cx.focus_handle(),
                trail: VecDeque::new(),
                later: Task::ready(()),
                _watch: watch,
            }
        });
        menu.read(cx).focus.clone().focus(window, cx);
        menu
    }

    /// The rows of one of the open menus.
    fn level(&self, level: usize) -> &[Row] {
        self.lit[..level]
            .iter()
            .fold(&self.rows, |rows, lit| lit.and_then(|ix| rows.get(ix)?.item()).map_or(rows, |item| &item.beside))
    }

    fn item(&self, level: usize) -> Option<&Item> {
        self.level(level).get((*self.lit.get(level)?)?)?.item()
    }

    /// Other rows. What is open stays when it is still there.
    fn set(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let names = |menu: &Self| {
            (0..menu.lit.len())
                .map(|level| menu.item(level).map(|item| (item.name.clone(), item.off)))
                .collect::<Vec<_>>()
        };
        let before = names(self);
        let soon = rows.iter().any(|row| matches!(row, Row::Soon(_)));
        self.high = if soon {
            self.scrolls.first().map_or(self.high, |list| self.high.max(list.bounds().size.height))
        } else {
            px(0.)
        };
        self.rows = rows;
        if names(self) != before {
            self.lit = vec![None];
        }
        cx.notify();
    }

    /// Lights a row or none, and with `open` also shows the menu beside it.
    fn light(&mut self, level: usize, ix: Option<usize>, open: bool, cx: &mut Context<Self>) {
        self.later = Task::ready(());
        let mut lit = self.lit[..level].to_vec();
        lit.push(ix);
        if open && ix.and_then(|ix| self.level(level).get(ix)?.item()).is_some_and(|item| !item.beside.is_empty()) {
            lit.push(None);
        }
        if lit != self.lit {
            self.lit = lit;
            cx.notify();
        }
    }

    fn pointed(&mut self, level: usize, ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.trail.back() != Some(&at) {
            self.trail.push_back(at);
        }
        if self.trail.len() > 4 {
            self.trail.pop_front();
        }
        let to = Some(ix).filter(|ix| self.level(level).get(*ix).is_some_and(Row::can));
        let another = self.lit.len() > level + 1 && self.lit[level] != Some(ix);
        let beside = self.panels.get(level + 1).filter(|_| another);
        if beside.is_some_and(|beside| heads_for(self.trail[0], at, *beside)) {
            self.later = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REST).await;
                let _ = this.update(cx, |this, cx| this.light(level, to, true, cx));
            });
            return;
        }
        // In the menu beside, the keyboard may have lit a row.
        if self.lit.get(level) != Some(&to) || self.lit.get(level + 1) != Some(&None) {
            self.light(level, to, true, cx);
        }
    }

    /// The menu that the keyboard is in.
    fn keyed(&self) -> usize {
        self.lit.iter().rposition(Option::is_some).unwrap_or(0)
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        let level = self.keyed();
        let items: Vec<usize> =
            self.level(level).iter().enumerate().filter(|(_, row)| row.can()).map(|(ix, _)| ix).collect();
        let at = self.lit[level].and_then(|lit| items.iter().position(|ix| *ix == lit));
        let next = match at {
            None => {
                if back {
                    items.len().checked_sub(1)
                } else {
                    Some(0)
                }
            }
            Some(at) if back => Some(at.checked_sub(1).unwrap_or(items.len() - 1)),
            Some(at) => Some((at + 1) % items.len()),
        };
        if let Some(ix) = next.and_then(|next| items.get(next)) {
            self.light(level, Some(*ix), false, cx);
            if let Some(scroll) = self.scrolls.get(level) {
                scroll.scroll_to_item(ix + 1);
            }
        }
    }

    /// Into the menu beside, on what holds now or else on its first row.
    fn enter(&mut self, cx: &mut Context<Self>) {
        let level = self.keyed();
        let Some(beside) = self.item(level).map(|item| &item.beside).filter(|beside| !beside.is_empty()) else {
            return;
        };
        let now = beside.iter().position(|row| row.can() && row.item().is_some_and(|item| item.now));
        let first = now.or_else(|| beside.iter().position(Row::can));
        self.lit.truncate(level + 1);
        self.light(level + 1, first, false, cx);
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        let level = self.keyed().saturating_sub(1);
        if let Some(lit @ Some(_)) = self.lit.get(level).copied() {
            self.light(level, lit, false, cx);
        }
    }

    fn take(&mut self, item: Option<Item>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = item.filter(|item| !item.off) else { return };
        match item.take {
            Some(take) if item.stays => window.defer(cx, move |window, cx| take(window, cx)),
            Some(take) => {
                // Closing gives the keyboard back first, so what this opens can have it. And whoever is told reads this menu.
                cx.emit(DismissEvent);
                window.defer(cx, move |window, cx| take(window, cx));
            }
            None => self.enter(cx),
        }
    }

    fn letter(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let item = self.rows.iter().filter_map(Row::item).find(|item| {
            !key.modifiers.modified() && item.letter.is_some_and(|letter| letter.eq_ignore_ascii_case(&key.key))
        });
        if let Some(item) = item.cloned() {
            cx.stop_propagation();
            self.take(Some(item), window, cx);
        }
    }

    /// The light behind the lit row, and whether that row is known to stand there. It is always the first child of the list.
    fn lamp(&self, level: usize, scroll: &ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> (Div, bool) {
        let lamp = div().absolute();
        let Some((ix, row)) = self.lit[level].and_then(|ix| Some((ix, scroll.bounds_for_item(ix + 1)?))) else {
            return (lamp, false);
        };
        // Another list begins with a light of its own.
        let id = format!("{}-{:?}", cx.entity_id(), &self.lit[..level]);
        let slow = |what: &str, to: Pixels, window: &mut Window, cx: &mut App| {
            px(transition(
                SharedString::from(format!("{what}-{id}")),
                to.as_f32(),
                Transition::new(theme::MOVE),
                window,
                cx,
            ))
        };
        let top = slow("top", row.top() - scroll.bounds().top(), window, cx);
        let high = slow("high", row.size.height, window, cx);
        let loses = self.level(level).get(ix).and_then(Row::item).is_some_and(|item| item.loses);
        (lamp.top(top).left(theme::TIGHT).right(theme::TIGHT).h(high).rounded(ROW_RADIUS).bg(light(loses, cx)), true)
    }

    fn row(
        &self,
        List { level, chevrons, lamp }: List,
        ix: usize,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let item = match row {
            Row::Item(item) => item,
            Row::Rule => return div().h(px(1.)).my(theme::TIGHT).flex_none().bg(theme.border).into_any_element(),
            Row::Soon(words) => {
                let words = div().text_size(theme::SMALL).text_color(quiet).child(words.clone());
                return h_flex()
                    .id("soon")
                    .px(theme::CLOSE)
                    .py(theme::ROW_SIDE)
                    .gap(theme::CLOSE)
                    .role(Role::Status)
                    .child(icons::works(theme::SMALL_ICON, quiet))
                    .child(words)
                    .into_any_element();
            }
            Row::Line(words) => {
                return div()
                    .max_w(theme::MENU)
                    .px(theme::CLOSE)
                    .py(theme::ROW_SIDE)
                    .whitespace_normal()
                    .text_size(theme::SMALL)
                    .text_color(quiet)
                    .child(words.clone())
                    .into_any_element();
            }
        };
        let lit = self.lit.get(level) == Some(&Some(ix));
        let open = lit && self.lit.len() > level + 1;
        let color = match (item.off, item.loses) {
            (true, _) => quiet,
            (false, true) => theme::danger(theme),
            (false, false) => theme.popover_foreground,
        };
        let icon = |icon| Icon::new(icon).with_size(theme::SMALL_ICON).flex_none();
        let sign = item.icon.clone().map(|icon| {
            (*icon).with_size(theme::ICON).flex_none().text_color(if lit || item.loses { color } else { quiet })
        });
        let keys = item.keys.as_ref().map(|keys| SharedString::from(Kbd::format(keys)));
        let label = [item.note.as_ref(), keys.as_ref(), item.about.as_ref()]
            .into_iter()
            .flatten()
            .map(SharedString::as_ref)
            .collect::<Vec<_>>()
            .join(", ");
        let label = match (item.off, label.is_empty()) {
            (_, true) => item.name.to_string(),
            (true, false) => format!("{}, not possible: {label}", item.name),
            (false, false) => format!("{}, {label}", item.name),
        };
        let note = match (&item.note, &item.keys) {
            (Some(note), _) => Some(div().flex_none().text_size(theme::SMALL).text_color(quiet).child(note.clone())),
            (None, Some(keys)) => Some(parts::caps(keys, cx)),
            (None, None) => item.letter.map(|letter| parts::cap(letter, cx)),
        };
        let end = match item.beside.is_empty() {
            false => Some(icon(IconName::ChevronRight).text_color(quiet).into_any_element()),
            true => chevrons.then(|| div().flex_none().w(theme::SMALL_ICON).into_any_element()),
        };
        let row = menu_row(h_flex().id((SharedString::from(format!("choice-{level}")), ix)))
            .flex_none()
            .gap(theme::CLOSE)
            .text_color(color)
            .role(Role::MenuItem)
            .aria_label(label)
            .aria_selected(lit)
            .aria_toggled(if item.now { Toggled::True } else { Toggled::False })
            .when(!item.beside.is_empty(), |d| d.aria_expanded(open))
            .when(lit && self.keyed() == level, |d| d.aria_active_descendant())
            // Until the list was drawn once, nobody knows where its rows stand.
            .when(lit && !lamp, |d| d.bg(light(item.loses, cx)))
            .when(item.about.is_some(), |d| d.h_auto().py(theme::TIGHT))
            .children(sign)
            .child(match &item.about {
                Some(about) => {
                    // Why something is not possible can be long.
                    let about = div()
                        .map(|d| if item.off { d.whitespace_normal() } else { d.truncate() })
                        .text_size(theme::SMALL)
                        .text_color(quiet)
                        .child(about.clone());
                    v_flex().flex_1().min_w_0().child(div().truncate().child(item.name.clone())).child(about)
                }
                None => div().flex_1().min_w_0().truncate().child(item.name.clone()),
            })
            .children(note)
            .children(item.now.then(|| icon(IconName::Check)))
            .children(end)
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, _, cx| this.pointed(level, ix, event.position, cx)),
            )
            .when(!item.off, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    this.light(level, Some(ix), true, cx);
                    this.take(this.item(level).cloned(), window, cx);
                }))
            });
        if !open {
            return row.test_support().into_any_element();
        }
        let beside = self.panel(level + 1, window, cx);
        let priority = layer_priority(POPUP_PRIORITY + level + 1);
        // Beside the row, or on the other side where the window ends. Its first row stands in line with this one.
        let place = canvas(
            move |row, window, cx| {
                let target = row.extend(Edges { top: INSET, right: theme::NEAR, bottom: INSET, left: theme::NEAR });
                let menu = anchored()
                    .attach(target, Anchor::TopRight)
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(theme::TIGHT)
                    .child(beside);
                let mut menu = deferred(menu).with_priority(priority).into_any_element();
                menu.prepaint_as_root(row.origin, AvailableSpace::min_size(), window, cx);
                menu
            },
            |_, mut menu, window, cx| menu.paint(window, cx),
        );
        row.relative().child(place.absolute().top_0().left_0().size_full()).test_support().into_any_element()
    }

    fn panel(&self, level: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.level(level).to_vec();
        let chevrons = rows.iter().any(|row| row.item().is_some_and(|item| !item.beside.is_empty()));
        let scroll = self.scrolls.get(level).cloned().unwrap_or_default();
        let high = theme::MODELS_MENU.min(window.viewport_size().height * theme::MENU_SHARE);
        let (lamp, known) = self.lamp(level, &scroll, window, cx);
        let list = List { level, chevrons, lamp: known };
        let drawn: Vec<AnyElement> =
            rows.iter().enumerate().map(|(ix, row)| self.row(list, ix, row, window, cx)).collect();
        let [least, most] = if level == 0 { self.wide } else { [theme::STRENGTHS_MENU, theme::MENU] };
        let this = cx.entity();
        let list = v_flex()
            .id(("choices", level))
            .p(theme::TIGHT)
            .max_h(high)
            .when(level == 0, |d| d.min_h(self.high))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(lamp)
            .children(drawn);
        floating(div().relative().child(list).vertical_scrollbar(&scroll), cx)
            .text_size(theme::BODY)
            .min_w(least)
            .max_w(most)
            .on_prepaint(move |bounds, _, cx| {
                this.update(cx, |this, cx| {
                    // Now the light can move to where the row stands.
                    if this.panels.get(level) != Some(&bounds) {
                        cx.notify();
                    }
                    this.panels.truncate(level);
                    this.panels.push(bounds);
                });
            })
            .into_any_element()
    }
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scrolls.truncate(self.lit.len());
        self.scrolls.resize_with(self.lit.len(), ScrollHandle::new);
        div()
            .id("choices")
            .role(Role::Menu)
            .aria_label(self.name)
            // The keys of the kit's own menus.
            .key_context("PopupMenu")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.enter(cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.leave(cx)))
            .on_action(
                cx.listener(|this, _: &Confirm, window, cx| this.take(this.item(this.keyed()).cloned(), window, cx)),
            )
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(DismissEvent)))
            .on_key_down(cx.listener(Self::letter))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                // The menus beside stand outside of this one.
                if !this.panels.iter().take(this.lit.len()).any(|panel| panel.contains(&event.position)) {
                    cx.emit(DismissEvent);
                }
            }))
            .child(self.panel(0, window, cx))
    }
}

/// What every menu and list that floats looks like: a raised card on a grey tray.
pub fn floating(inside: impl IntoElement, cx: &App) -> Div {
    let theme = cx.theme();
    let tray = panel::tray(cx)
        .occlude()
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(theme.foreground.opacity(0.1))
        .shadow_lg();
    tray.child(panel::card(cx).child(inside))
}

/// A row in one of them.
pub fn menu_row<T: Styled>(row: T) -> T {
    row.h(theme::NAV_ROW).my(px(1.)).px(theme::CLOSE).py_0().rounded(ROW_RADIUS)
}

/// Behind the lit row. What takes something away has a red one.
fn light(loses: bool, cx: &App) -> Hsla {
    if loses { theme::danger(cx.theme()).opacity(theme::RED_LIGHT) } else { cx.theme().sidebar_accent }
}

/// Whether the pointer moves to the menu beside: it is between its last place and the two near corners of that menu.
fn heads_for(was: Point<Pixels>, now: Point<Pixels>, menu: Bounds<Pixels>) -> bool {
    let side = if menu.left() >= now.x { menu.left() } else { menu.right() };
    let (whole, gone) = ((side - was.x).as_f32(), (now.x - was.x).as_f32());
    if whole == 0. || gone / whole <= 0. {
        return false;
    }
    let part = (gone / whole).min(1.);
    let edge = |corner: Pixels| was.y + (corner - was.y) * part;
    (edge(menu.top())..=edge(menu.bottom())).contains(&now.y)
}

#[cfg(test)]
mod tests;
