//! How a menu looks: its rows, the light behind the lit one, and the card and the tray around them.

use super::super::{icons, panel, parts};
use super::{INSET, Menu, ROW_RADIUS, Row};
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

/// What the rows of one open list have in common.
#[derive(Clone, Copy)]
struct List {
    level: usize,
    /// One of them opens a list beside it, so the others leave room for its arrow.
    chevrons: bool,
    /// The light is known to stand behind the lit one.
    lamp: bool,
}

impl Menu {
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
