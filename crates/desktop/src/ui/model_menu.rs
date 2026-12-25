//! The menu that a model or a mode is chosen from: the models, and beside each one how hard it can think. New task and the
//! prompt box of a session share it. The kit's own menu can neither choose nor mark a row that opens another menu, and closes
//! that menu when the pointer crosses the next row on its way to it.

use super::{icons, picker};
use crate::theme;
use agentmind_desktop::app::{Mode, Model};
use agentmind_desktop::task::{self, Picked};
use agentmind_desktop::words;
use gpui_kit::accesskit::Toggled;
use gpui_kit::base::actions::{Cancel, Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::base::layer_priority;
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer may rest on another row while it is on its way to the menu beside.
const REST: Duration = Duration::from_millis(250);

type Take = Rc<dyn Fn(&mut Window, &mut App)>;
pub type Pick = Rc<dyn Fn(Picked, &mut App)>;
pub type PickMode = Rc<dyn Fn(Option<Mode>, &mut App)>;

#[derive(Clone)]
pub enum Row {
    Item(Item),
    /// Words that cannot be chosen.
    Line(SharedString),
    Rule,
}

#[derive(Clone, Default)]
pub struct Item {
    pub name: SharedString,
    pub icon: Option<Box<Icon>>,
    /// Quiet words at its end.
    pub note: Option<SharedString>,
    /// What it means, in one quiet line below its name.
    pub about: Option<SharedString>,
    /// It is what holds now.
    pub now: bool,
    pub take: Option<Take>,
    /// The menu beside it.
    pub beside: Vec<Row>,
}

impl Row {
    fn item(&self) -> Option<&Item> {
        match self {
            Self::Item(item) => Some(item),
            _ => None,
        }
    }
}

/// The models with their strengths. The first ones stand here, and the rest behind a last row.
pub fn models(all: &[Model], now: &Picked, pick: Pick) -> Vec<Row> {
    let row = |model: &Model| {
        let same = now.model.as_ref().is_some_and(|now| now.id == model.id);
        let take = |effort: Option<String>| {
            let (pick, picked) = (pick.clone(), Picked { model: Some(model.clone()), effort });
            Some(Rc::new(move |_: &mut Window, cx: &mut App| pick(picked.clone(), cx)) as Take)
        };
        let strength = |effort: String| {
            Row::Item(Item {
                name: words::effort(&effort).into(),
                note: (model.effort.as_ref() == Some(&effort)).then(|| "Default".into()),
                now: same && now.effort.as_ref() == Some(&effort),
                take: take(Some(effort)),
                ..Item::default()
            })
        };
        let beside = task::strengths(model).into_iter().map(strength).collect();
        Row::Item(Item { name: words::model(&model.name).to_string().into(), now: same, take: take(model.effort.clone()), beside, ..Item::default() })
    };
    let (main, more) = task::main_models(all);
    let more: Vec<Row> = more.into_iter().map(row).collect();
    let now = more.iter().any(|row| row.item().is_some_and(|item| item.now));
    let last = (!more.is_empty()).then(|| Row::Item(Item { name: "More models".into(), now, beside: more, ..Item::default() }));
    main.into_iter().map(row).chain(last).collect()
}

/// The modes with what each allows. `free` is the line of a first row that leaves it to the agent, where that is possible.
pub fn modes(all: &[Mode], now: Option<&str>, free: Option<String>, pick: PickMode) -> Vec<Row> {
    let row = |mode: Option<&Mode>, name: &str, about: &str| {
        let (pick, picked, id) = (pick.clone(), mode.cloned(), mode.map(|mode| mode.id.as_str()));
        let take = move |_: &mut Window, cx: &mut App| pick(picked.clone(), cx);
        let about = Some(about.to_string().into()).filter(|about: &SharedString| !about.is_empty());
        Row::Item(Item { name: name.to_string().into(), icon: Some(Box::new(icons::mode(id))), about, now: id == now, take: Some(Rc::new(take)), ..Item::default() })
    };
    let first = free.map(|about| row(None, "Default", &about));
    first.into_iter().chain(all.iter().map(|mode| row(Some(mode), &mode.name, &mode.about))).collect()
}

/// The words of the button: "Opus 5.5 · High". The strength is quieter.
pub fn label(model: impl Into<SharedString>, effort: Option<String>, cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    h_flex()
        .min_w_0()
        .child(div().min_w_0().truncate().child(model.into()))
        .children(effort.map(|effort| div().flex_none().text_color(quiet).child(format!(" · {effort}"))))
        .child(Icon::new(IconName::ChevronDown).with_size(px(12.)).text_color(quiet).flex_none().ml(theme::TIGHT))
}

struct Menu {
    name: &'static str,
    rows: Vec<Row>,
    /// One for each menu that is open, from the first one on: the row that is lit in it.
    lit: Vec<Option<usize>>,
    /// Where each of them stands, and how far it is scrolled.
    panels: Vec<Bounds<Pixels>>,
    scrolls: Vec<ScrollHandle>,
    focus: FocusHandle,
    /// The last places of the pointer.
    trail: VecDeque<Point<Pixels>>,
    later: Task<()>,
}

impl EventEmitter<DismissEvent> for Menu {}

impl Menu {
    fn new(name: &'static str, rows: Vec<Row>, cx: &mut Context<Self>) -> Self {
        let first = rows.iter().position(|row| row.item().is_some_and(|item| item.now && !item.beside.is_empty()));
        Self { name, rows, lit: vec![first], panels: Vec::new(), scrolls: Vec::new(), focus: cx.focus_handle(), trail: VecDeque::new(), later: Task::ready(()) }
    }

    /// The rows of one of the open menus.
    fn level(&self, level: usize) -> &[Row] {
        self.lit[..level].iter().fold(&self.rows, |rows, lit| lit.and_then(|ix| rows.get(ix)?.item()).map_or(rows, |item| &item.beside))
    }

    fn item(&self, level: usize) -> Option<&Item> {
        self.level(level).get((*self.lit.get(level)?)?)?.item()
    }

    /// Other rows, as when the list came. What is open stays when it is still there.
    fn set(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let names = |menu: &Self| (0..menu.lit.len()).map(|level| menu.item(level).map(|item| item.name.clone())).collect::<Vec<_>>();
        let before = names(self);
        self.rows = rows;
        if names(self) != before {
            self.lit = vec![None];
        }
        cx.notify();
    }

    /// Lights a row, and with `open` also shows the menu beside it.
    fn light(&mut self, level: usize, ix: usize, open: bool, cx: &mut Context<Self>) {
        self.later = Task::ready(());
        let mut lit = self.lit[..level].to_vec();
        lit.push(Some(ix));
        if open && self.level(level).get(ix).and_then(Row::item).is_some_and(|item| !item.beside.is_empty()) {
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
        let another = self.lit.len() > level + 1 && self.lit[level] != Some(ix);
        let beside = self.panels.get(level + 1).filter(|_| another);
        if beside.is_some_and(|beside| heads_for(self.trail[0], at, *beside)) {
            self.later = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REST).await;
                let _ = this.update(cx, |this, cx| this.light(level, ix, true, cx));
            });
            return;
        }
        // In the menu beside, the keyboard may have lit a row.
        if self.lit.get(level) != Some(&Some(ix)) || self.lit.get(level + 1) != Some(&None) {
            self.light(level, ix, true, cx);
        }
    }

    /// The menu that the keyboard is in.
    fn keyed(&self) -> usize {
        self.lit.iter().rposition(Option::is_some).unwrap_or(0)
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        let level = self.keyed();
        let items: Vec<usize> = self.level(level).iter().enumerate().filter(|(_, row)| row.item().is_some()).map(|(ix, _)| ix).collect();
        let at = self.lit[level].and_then(|lit| items.iter().position(|ix| *ix == lit));
        let next = match at {
            None => if back { items.len().checked_sub(1) } else { Some(0) },
            Some(at) if back => Some(at.checked_sub(1).unwrap_or(items.len() - 1)),
            Some(at) => Some((at + 1) % items.len()),
        };
        if let Some(ix) = next.and_then(|next| items.get(next)) {
            self.light(level, *ix, false, cx);
            if let Some(scroll) = self.scrolls.get(level) {
                scroll.scroll_to_item(*ix);
            }
        }
    }

    /// Into the menu beside, on what holds now or else on its first row.
    fn enter(&mut self, cx: &mut Context<Self>) {
        let level = self.keyed();
        let Some(beside) = self.item(level).map(|item| &item.beside).filter(|beside| !beside.is_empty()) else { return };
        let first = beside.iter().position(|row| row.item().is_some_and(|item| item.now)).unwrap_or(0);
        self.lit.truncate(level + 1);
        self.light(level + 1, first, false, cx);
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        let level = self.keyed().saturating_sub(1);
        if let Some(Some(ix)) = self.lit.get(level).copied() {
            self.light(level, ix, false, cx);
        }
    }

    fn take(&mut self, level: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.item(level).and_then(|item| item.take.clone()) {
            Some(take) => {
                // Later, because whoever is told reads this menu.
                window.defer(cx, move |window, cx| take(window, cx));
                cx.emit(DismissEvent);
            }
            None => self.enter(cx),
        }
    }

    fn row(&self, level: usize, ix: usize, row: &Row, chevrons: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let item = match row {
            Row::Item(item) => item,
            Row::Rule => return div().h(px(1.)).my(theme::TIGHT).flex_none().bg(theme.border).into_any_element(),
            Row::Line(words) => {
                return div().max_w(theme::MENU).px(theme::CLOSE).py(theme::ROW_SIDE).whitespace_normal().text_size(theme::SMALL).text_color(quiet).child(words.clone()).into_any_element();
            }
        };
        let lit = self.lit.get(level) == Some(&Some(ix));
        let open = lit && self.lit.len() > level + 1;
        let icon = |icon| Icon::new(icon).with_size(theme::SMALL_ICON).flex_none();
        let note = item.note.clone().map(|note| div().flex_none().text_size(theme::SMALL).text_color(quiet).child(note));
        let label = [Some(&item.name), item.note.as_ref(), item.about.as_ref()].into_iter().flatten().map(SharedString::as_ref).collect::<Vec<_>>().join(", ");
        let end = match item.beside.is_empty() {
            false => Some(icon(IconName::ChevronRight).text_color(quiet).into_any_element()),
            true => chevrons.then(|| div().flex_none().w(theme::SMALL_ICON).into_any_element()),
        };
        let row = picker::menu_row(h_flex().id((SharedString::from(format!("choice-{level}")), ix)))
            .flex_none()
            .gap(theme::CLOSE)
            .role(Role::MenuItem)
            .aria_label(label)
            .aria_selected(lit)
            .aria_toggled(if item.now { Toggled::True } else { Toggled::False })
            .when(!item.beside.is_empty(), |d| d.aria_expanded(open))
            .when(lit && self.keyed() == level, |d| d.aria_active_descendant())
            .when(lit, |d| d.bg(theme.accent).text_color(theme.accent_foreground))
            .when(item.about.is_some(), |d| d.h_auto().py(theme::TIGHT))
            .children(item.icon.clone().map(|icon| (*icon).with_size(theme::ICON).flex_none()))
            .child(match &item.about {
                Some(about) => {
                    let about = div().truncate().text_size(theme::SMALL).text_color(quiet).child(about.clone());
                    v_flex().flex_1().min_w_0().child(div().truncate().child(item.name.clone())).child(about)
                }
                None => div().flex_1().min_w_0().truncate().child(item.name.clone()),
            })
            .children(note)
            .children(item.now.then(|| icon(IconName::Check)))
            .children(end)
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| this.pointed(level, ix, event.position, cx)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.light(level, ix, true, cx);
                this.take(level, window, cx);
            }));
        if !open {
            return row.into_any_element();
        }
        let beside = self.panel(level + 1, window, cx);
        let priority = layer_priority(level + 1);
        // Beside the row, or on the other side where the window ends.
        let place = canvas(
            move |row, window, cx| {
                let target = row.extend(Edges { top: theme::TIGHT, right: theme::CLOSE, bottom: theme::TIGHT, left: theme::CLOSE });
                let menu = anchored().attach(target, Anchor::TopRight).anchor(Anchor::TopLeft).snap_to_window_with_margin(theme::TIGHT).child(beside);
                let mut menu = deferred(menu).with_priority(priority).into_any_element();
                menu.prepaint_as_root(row.origin, AvailableSpace::min_size(), window, cx);
                menu
            },
            |_, mut menu, window, cx| menu.paint(window, cx),
        );
        row.relative().child(place.absolute().top_0().left_0().size_full()).into_any_element()
    }

    fn panel(&self, level: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.level(level).to_vec();
        let chevrons = rows.iter().any(|row| row.item().is_some_and(|item| !item.beside.is_empty()));
        let scroll = self.scrolls.get(level).cloned().unwrap_or_default();
        let high = theme::MODELS_MENU.min(window.viewport_size().height * 0.5);
        let drawn: Vec<AnyElement> = rows.iter().enumerate().map(|(ix, row)| self.row(level, ix, row, chevrons, window, cx)).collect();
        let this = cx.entity();
        let list = v_flex().id(("choices", level)).p(theme::TIGHT).max_h(high).overflow_y_scroll().track_scroll(&scroll).children(drawn);
        picker::floating(cx)
            .relative()
            .text_size(theme::BODY)
            .min_w(if level == 0 { theme::SMALL_MENU } else { theme::STRENGTHS_MENU })
            .max_w(theme::MENU)
            .child(list)
            .vertical_scrollbar(&scroll)
            .on_prepaint(move |bounds, _, cx| {
                this.update(cx, |this, _| {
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
            .on_action(cx.listener(|this, _: &Confirm, window, cx| this.take(this.keyed(), window, cx)))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(DismissEvent)))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                // The menus beside stand outside of this one.
                if !this.panels.iter().take(this.lit.len()).any(|panel| panel.contains(&event.position)) {
                    cx.emit(DismissEvent);
                }
            }))
            .child(self.panel(0, window, cx))
    }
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

/// A button with this menu above it.
pub struct Opener {
    button: FocusHandle,
    open: Option<(Entity<Menu>, [Subscription; 2])>,
}

impl Opener {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { button: cx.focus_handle(), open: None }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Not inside an update of the owner, because `rows` reads it.
    fn show<T: 'static>(this: &Entity<Self>, open: bool, name: &'static str, owner: &Entity<T>, rows: fn(&Entity<T>, &mut App) -> Vec<Row>, window: &mut Window, cx: &mut App) {
        let menu = open.then(|| {
            let all = rows(owner, cx);
            cx.new(|cx| Menu::new(name, all, cx))
        });
        if let Some(menu) = &menu {
            menu.read(cx).focus.clone().focus(window, cx);
        }
        let owner = owner.clone();
        this.update(cx, |this, cx| {
            this.open = menu.map(|menu| {
                let closes = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
                    this.open = None;
                    this.button.focus(window, cx);
                    cx.notify();
                });
                // The list can come while the menu is open.
                let changes = cx.observe(&owner, move |this, owner, cx| {
                    let all = rows(&owner, cx);
                    if let Some((menu, _)) = &this.open {
                        menu.update(cx, |menu, cx| menu.set(all, cx));
                    }
                });
                (menu, [closes, changes])
            });
            cx.notify();
        });
    }

    pub fn draw<T: 'static>(this: &Entity<Self>, name: &'static str, owner: &Entity<T>, rows: fn(&Entity<T>, &mut App) -> Vec<Row>, button: Button, cx: &App) -> impl IntoElement + use<T> {
        Self::hang(this, name, owner, rows, button, false, cx)
    }

    /// The button of a mode, which stands before the send button. In a narrow box only its icon is left.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_mode<T: 'static>(this: &Entity<Self>, owner: &Entity<T>, rows: fn(&Entity<T>, &mut App) -> Vec<Row>, id: Option<&str>, name: String, narrow: bool, disabled: bool, cx: &App) -> impl IntoElement + use<T> {
        let said = format!("Mode: {name}");
        let words = label(if narrow { String::new() } else { name }, None, cx);
        let button = picker::button("Mode", icons::mode(id), words, false, true, this.read(cx).is_open(), disabled, cx).when(narrow, |b| b.tooltip(said.clone()));
        div().flex_none().max_w(theme::COMPUTER).child(Self::hang(this, "Mode", owner, rows, button.accessibility_label(said), true, cx))
    }

    /// `right` lets the menu end where the button does.
    fn hang<T: 'static>(this: &Entity<Self>, name: &'static str, owner: &Entity<T>, rows: fn(&Entity<T>, &mut App) -> Vec<Row>, button: Button, right: bool, cx: &App) -> impl IntoElement + use<T> {
        let menu = this.read(cx).open.as_ref().map(|(menu, _)| menu.clone());
        let (view, owner) = (this.clone(), owner.clone());
        Popover::new((name, 1usize))
            .anchor(if right { Anchor::BottomRight } else { Anchor::BottomLeft })
            .offset(theme::TIGHT)
            .appearance(false)
            // The menu closes itself, and knows which others belong to it.
            .overlay_closable(false)
            .open(menu.is_some())
            .on_open_change(move |open, window, cx| Self::show(&view, *open, name, &owner, rows, window, cx))
            .trigger(button.track_focus(&this.read(cx).button))
            .content(move |_, _, _| div().map(|d| if right { d.mr(-picker::ASIDE) } else { d.ml(-picker::ASIDE) }).children(menu.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::heads_for;
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn the_menu_beside_stays_open_while_the_pointer_moves_to_it() {
        let menu = |x: f32| Bounds::new(point(px(x), px(100.)), size(px(100.), px(200.)));
        let at = |x: f32, y: f32| point(px(x), px(y));
        assert!(heads_for(at(100., 110.), at(120., 130.), menu(200.)), "across the rows below");
        assert!(heads_for(at(300., 110.), at(280., 130.), menu(50.)), "also to the other side");
        assert!(!heads_for(at(100., 110.), at(101., 130.), menu(200.)), "down the list");
        assert!(!heads_for(at(100., 110.), at(100., 140.), menu(200.)) && !heads_for(at(120., 110.), at(100., 112.), menu(200.)));
    }
}
