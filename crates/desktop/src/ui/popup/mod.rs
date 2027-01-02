//! The kit's own menu can neither choose nor mark a row that opens another menu, and closes that menu when the pointer
//! crosses the next row on its way to it.

mod drawn;
mod opens;

use super::parts;
pub use drawn::{floating, menu_row};
use gpui_kit::base::ElementExt;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::*;
pub use opens::{At, Opener, Opens};
use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer may rest on another row while it is on its way to the menu beside.
const REST: Duration = Duration::from_millis(250);

/// A menu beside with more rows than this gets its field.
const FEW: usize = 8;

/// From the edge of a menu to its rows. It begins that far before its button, so their icons stand in one line.
pub const INSET: Pixels = px(10.);
/// The corners of a row, of the card and of the tray share one center.
pub const ROW_RADIUS: Pixels = px(5.);

pub fn with_menu<E: InteractiveElement + ElementExt>(
    on: E,
    name: &'static str,
    at: Option<Entity<At>>,
    rows: impl Fn(&mut App) -> Vec<Row> + 'static,
) -> E {
    let show = Rc::new(move |place_of: Point<Pixels>, window: &mut Window, cx: &mut App| {
        let at = at.clone().unwrap_or_else(|| place(cx));
        let owner = cx.new(|_| ());
        // Now, because what a row says and whether it can be taken belongs to this moment.
        let rows = rows(cx);
        At::show(&at, place_of, name, &owner, move |_, _| rows.clone(), window, cx);
    });
    let (stands, keyed) = (Rc::new(Cell::new(Bounds::default())), show.clone());
    let now = stands.clone();
    on.on_prepaint(move |bounds, _, _| now.set(bounds))
        .on_action(move |_: &ShowContextMenu, window, cx| keyed(stands.get().bottom_left(), window, cx))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            show(event.position, window, cx);
        })
}

struct Place(Entity<At>);

impl Global for Place {}

/// Where the window draws these menus. A dialog lies above it and has a place of its own.
pub fn place(cx: &mut App) -> Entity<At> {
    if !cx.has_global::<Place>() {
        let at = cx.new(|_| At::default());
        cx.set_global(Place(at));
    }
    cx.global::<Place>().0.clone()
}

pub type Take = Rc<dyn Fn(&mut Window, &mut App)>;
type Rows<T> = Rc<dyn Fn(&Entity<T>, &mut App) -> Vec<Row>>;

#[derive(Clone)]
pub enum Row {
    Item(Item),
    Line(SharedString),
    /// Such words while something is looked for.
    Soon(SharedString),
    Rule,
    /// A rule, and what stands below it in the first menu changes while that is open. So it keeps the height that it opened
    /// with and scrolls by itself, and nothing above it moves.
    Below,
}

#[derive(Clone, Default)]
pub struct Item {
    pub name: SharedString,
    pub icon: Option<Box<Icon>>,
    pub note: Option<SharedString>,
    pub keys: Option<Keystroke>,
    pub about: Option<SharedString>,
    /// Shown when the pointer rests on the row, for what is true of it and changes nothing in it.
    // Boxed: a row of the menu is as large as its largest item, and clippy stops at 200 bytes more than the smallest.
    pub tip: Option<Box<SharedString>>,
    /// The key that takes it while the menu is open.
    pub letter: Option<&'static str>,
    pub now: bool,
    /// Not possible now. The note or the line below its name says why.
    pub off: bool,
    /// It takes something away for good, so it is red.
    pub loses: bool,
    /// The menu goes on after it, because it changes the rows below.
    pub stays: bool,
    pub take: Option<Take>,
    pub beside: Vec<Row>,
    /// What the field above a long menu beside says.
    pub find: Option<&'static str>,
}

impl Item {
    pub fn new(
        name: impl Into<SharedString>,
        icon: impl Into<Icon>,
        take: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { name: name.into(), icon: Some(Box::new(icon.into())), take: Some(Rc::new(take)), ..Self::default() }
    }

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

    fn can(&self) -> bool {
        self.item().is_some_and(|item| !item.off)
    }
}

struct Field {
    /// The lit rows that lead to its menu.
    path: Vec<Option<usize>>,
    input: Entity<InputState>,
    /// The list keeps its height, so that the field stays where it is while rows go.
    high: Pixels,
    _watch: Subscription,
}

pub struct Menu {
    name: &'static str,
    rows: Vec<Row>,
    /// The least and the most that the first one is wide.
    wide: [Pixels; 2],
    /// One for each menu that is open, from the first one on: the row that is lit in it.
    lit: Vec<Option<usize>>,
    panels: Vec<Bounds<Pixels>>,
    scrolls: Vec<ScrollHandle>,
    /// Where the rows before `Row::Below` stand. They never scroll.
    still: ScrollHandle,
    /// The least height of the first one: while something is looked for, no row moves away from the pointer.
    high: Pixels,
    /// A right click opened it: nobody would look for rows below its end, so it is as high as the window has room.
    whole: bool,
    focus: FocusHandle,
    trail: VecDeque<Point<Pixels>>,
    later: Task<()>,
    field: Option<Field>,
    _watch: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for Menu {}

impl Menu {
    /// `rows` is asked again whenever the owner changes. Not inside an update of the owner when `rows` reads it.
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
            let watch = [
                cx.observe(owner, move |this: &mut Self, owner, cx| {
                    let all = rows(&owner, cx);
                    this.set(all, cx);
                }),
                cx.observe_in(&cx.entity(), window, |this, _, window, cx| this.offer_field(window, cx)),
            ];
            Self {
                name,
                rows: all,
                wide,
                lit: vec![first],
                panels: Vec::new(),
                scrolls: Vec::new(),
                still: ScrollHandle::new(),
                high: px(0.),
                whole: false,
                focus: cx.focus_handle(),
                trail: VecDeque::new(),
                later: Task::ready(()),
                field: None,
                _watch: watch,
            }
        });
        menu.read(cx).focus.clone().focus(window, cx);
        menu
    }

    fn level(&self, level: usize) -> &[Row] {
        self.of(&self.lit[..level])
    }

    /// The rows of the menu that `lit` leads to.
    fn of(&self, lit: &[Option<usize>]) -> &[Row] {
        lit.iter()
            .fold(&self.rows, |rows, lit| lit.and_then(|ix| rows.get(ix)?.item()).map_or(rows, |item| &item.beside))
    }

    /// Which rows of a menu stand still above the others.
    fn above(&self, level: usize) -> usize {
        let below = self.rows.iter().position(|row| matches!(row, Row::Below));
        below.filter(|_| level == 0).map_or(0, |ix| ix + 1)
    }

    fn item(&self, level: usize) -> Option<&Item> {
        self.level(level).get((*self.lit.get(level)?)?)?.item()
    }

    /// The menu with a field among the open ones, and what the field says.
    fn finds(&self) -> Option<(usize, &'static str)> {
        (1..self.lit.len()).find_map(|level| {
            let item = self.item(level - 1).filter(|item| item.beside.len() > FEW)?;
            Some((level, item.find?))
        })
    }

    /// It has the keyboard as long as its menu is open.
    fn offer_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.finds().map(|(level, says)| (self.lit[..level].to_vec(), says));
        if wanted.as_ref().map(|(path, _)| path) == self.field.as_ref().map(|field| &field.path) {
            return;
        }
        let had = self.field.take();
        if let Some((path, says)) = wanted {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(says));
            let watch = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.find(cx);
                }
            });
            input.update(cx, |input, cx| input.focus(window, cx));
            self.field = Some(Field { path, input, high: px(0.), _watch: watch });
        } else if had.is_some_and(|field| field.input.focus_handle(cx).is_focused(window)) {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn typed(&self, level: usize, cx: &App) -> SharedString {
        let field = self.field.as_ref().filter(|field| field.path[..] == self.lit[..level]);
        field.map(|field| field.input.read(cx).value()).unwrap_or_default()
    }

    /// The rows of a menu that fit what was typed above it.
    fn found(&self, level: usize, cx: &App) -> Vec<usize> {
        let typed = self.typed(level, cx);
        let fit = |row: &Row| {
            typed.trim().is_empty()
                || row.item().is_some_and(|item| {
                    fits(&typed, &format!("{} {}", item.name, item.note.as_deref().unwrap_or_default()))
                })
        };
        self.level(level).iter().enumerate().filter(|(_, row)| fit(row)).map(|(ix, _)| ix).collect()
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let Some((level, _)) = self.finds() else { return };
        let list = self.scrolls.get(level).cloned().unwrap_or_default();
        list.set_offset(Point::default());
        // Enter takes the first one that was found.
        let first = self.found(level, cx).into_iter().find(|ix| self.level(level)[*ix].can());
        let first = first.filter(|_| !self.typed(level, cx).trim().is_empty());
        self.light(level, first, false, cx);
        cx.notify();
    }

    fn set(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let names = |menu: &Self| {
            (0..menu.lit.len())
                .map(|level| menu.item(level).map(|item| (item.name.clone(), item.off)))
                .collect::<Vec<_>>()
        };
        let before = names(self);
        let soon = rows.iter().any(|row| matches!(row, Row::Soon(_)));
        let drawn = self.scrolls.first().map_or(px(0.), |list| list.bounds().size.height);
        self.rows = rows;
        self.high = match self.above(0) {
            0 if soon => self.high.max(drawn),
            0 => px(0.),
            _ if self.high > px(0.) => self.high,
            _ => drawn,
        };
        // A lit row is found again by its name, so that the menus beside and what was typed there stay while the rows
        // change their order. Only when one is gone or turned off, they close.
        let mut lit = Vec::new();
        for (was, ix) in before.iter().zip(&self.lit) {
            let Some((name, off)) = was else {
                lit.push(None);
                continue;
            };
            let same =
                |ix: &usize| self.of(&lit)[*ix].item().is_some_and(|item| item.name == *name && item.off == *off);
            let now = ix.filter(|ix| *ix < self.of(&lit).len() && same(ix));
            match now.or_else(|| (0..self.of(&lit).len()).find(same)) {
                Some(now) => lit.push(Some(now)),
                None => {
                    (self.lit, self.later) = (vec![None], Task::ready(()));
                    cx.notify();
                    return;
                }
            }
        }
        if let Some(field) = self.field.as_mut().filter(|field| self.lit.starts_with(&field.path)) {
            field.path = lit[..field.path.len()].to_vec();
        }
        self.lit = lit;
        cx.notify();
    }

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
        // Until the next frame the pointer moves over rows that went.
        if level >= self.lit.len() {
            return;
        }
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
        // In the menu beside, the keyboard may have lit a row. What was typed there keeps its light.
        let finds = self.lit.len() == level + 2 && self.finds().is_some_and(|(at, _)| at == level + 1);
        if self.lit.get(level) != Some(&to) || (self.lit.get(level + 1) != Some(&None) && !finds) {
            self.light(level, to, true, cx);
        }
    }

    fn keyed(&self) -> usize {
        let lit = self.lit.iter().rposition(Option::is_some).unwrap_or(0);
        lit.max(self.finds().map_or(0, |(level, _)| level))
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        let level = self.keyed();
        let items: Vec<usize> = self.found(level, cx).into_iter().filter(|ix| self.level(level)[*ix].can()).collect();
        let at = self.lit[level].and_then(|lit| items.iter().position(|ix| *ix == lit));
        let next = match at {
            None | Some(0) if back => items.len().wrapping_sub(1),
            None => 0,
            Some(at) if back => at - 1,
            Some(at) => (at + 1) % items.len(),
        };
        if let Some(ix) = items.get(next) {
            self.light(level, Some(*ix), false, cx);
            if let Some((scroll, ix)) = self.scrolls.get(level).zip(ix.checked_sub(self.above(level))) {
                scroll.scroll_to_item(ix + 1);
            }
        }
    }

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
                // Closing gives the keyboard back first, so what this opens can have it. Who is told reads this menu.
                cx.emit(DismissEvent);
                window.defer(cx, move |window, cx| take(window, cx));
            }
            None => self.enter(cx),
        }
    }

    fn letter(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // In the field it is a letter of a word.
        if !self.focus.is_focused(window) {
            return;
        }
        let key = &event.keystroke;
        let item = self.rows.iter().filter_map(Row::item).find(|item| {
            !key.modifiers.modified() && item.letter.is_some_and(|letter| letter.eq_ignore_ascii_case(&key.key))
        });
        if let Some(item) = item.cloned() {
            cx.stop_propagation();
            self.take(Some(item), window, cx);
        }
    }
}

/// Whether every typed word is in the row.
pub fn fits(typed: &str, row: &str) -> bool {
    let row = row.to_lowercase();
    typed.to_lowercase().split_whitespace().all(|word| row.contains(word))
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
