use super::super::{icons, panel, parts};
use super::{INSET, Menu, ROW_RADIUS, Row};
use crate::theme;
use gpui_kit::accesskit::Toggled;
use gpui_kit::base::actions::{Cancel, Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::base::{POPUP_PRIORITY, layer_priority};
use gpui_kit::component::input::{Input, MoveLeft, MoveRight};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, tooltip::Tooltip, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;

#[derive(Clone, Copy)]
struct List {
    level: usize,
    /// The number of its first row: the rows of a menu can stand in two lists.
    from: usize,
    /// The light is known to stand behind the lit one.
    lamp: bool,
}

impl Menu {
    /// Also says whether the lit row is known to stand there. The light is always the first child of the list.
    fn lamp(
        &self,
        level: usize,
        rows: Range<usize>,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, bool) {
        let lamp = div().absolute();
        let lit = self.lit[level].filter(|ix| rows.contains(ix));
        let Some((ix, row)) = lit.and_then(|ix| Some((ix, scroll.bounds_for_item(ix - rows.start + 1)?))) else {
            return (lamp, false);
        };
        // Another list begins with a light of its own.
        let id = format!("{}-{:?}-{}", cx.entity_id(), &self.lit[..level], rows.start);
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
        List { level, lamp, .. }: List,
        ix: usize,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let item = match row {
            Row::Item(item) => item,
            Row::Rule | Row::Below => {
                return div().h(px(1.)).my(theme::TIGHT).flex_none().bg(theme.border).into_any_element();
            }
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
        let end = (!item.beside.is_empty()).then(|| icon(IconName::ChevronRight).text_color(quiet));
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
            .when_some(item.tip.as_deref().cloned(), |d, tip| {
                d.tooltip(move |window, cx| Tooltip::new(tip.clone()).max_w(theme::MENU_WIDTH).build(window, cx))
            })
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
                    if level >= this.lit.len() {
                        return;
                    }
                    this.light(level, Some(ix), true, cx);
                    this.take(this.item(level).cloned(), window, cx);
                }))
            });
        if !open {
            return row.test_support().into_any_element();
        }
        let beside = self.panel(level + 1, window, cx);
        let priority = layer_priority(POPUP_PRIORITY + level + 1);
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
        let scroll = self.scrolls.get(level).cloned().unwrap_or_default();
        let window_high = window.viewport_size().height;
        let most_high = match self.whole && level == 0 {
            true => window_high - theme::CLOSE * 4.,
            false => theme::MODELS_MENU.min(window_high * theme::MENU_SHARE),
        };
        let above = self.above(level);
        let found = self.found(level, cx);
        // A row that does not fit leaves an empty one, so that every other keeps its number.
        let mut part = |within: Range<usize>, scroll: &ScrollHandle| {
            let (lamp, known) = self.lamp(level, within.clone(), scroll, window, cx);
            let list = List { level, from: within.start, lamp: known };
            let draw = |(ix, row)| match found.binary_search(&(ix + list.from)) {
                Ok(_) => self.row(list, ix + list.from, row, window, cx),
                Err(_) => div().into_any_element(),
            };
            std::iter::once(lamp.into_any_element())
                .chain(rows[within].iter().enumerate().map(draw))
                .collect::<Vec<AnyElement>>()
        };
        // Its rule is the last one, and stands outside of the list.
        let still = (above > 0).then(|| {
            let rows = part(0..above - 1, &self.still);
            (v_flex().id("still").p(theme::TIGHT).track_scroll(&self.still).children(rows), above - 1)
        });
        let drawn = part(above..rows.len(), &scroll);
        let field = self.field.as_ref().filter(|field| field.path[..] == self.lit[..level]);
        let [least, most] = match (level, field) {
            (0, _) if above > 0 => [theme::MENU; 2],
            (0, _) => self.wide,
            (_, Some(_)) => [theme::MENU; 2],
            _ => [theme::STRENGTHS_MENU, theme::MENU],
        };
        let least_high = if level == 0 { self.high } else { field.map_or(px(0.), |field| field.high) };
        let quiet = cx.theme().muted_foreground;
        let none =
            found.is_empty().then(|| div().px(theme::CLOSE).py(theme::ROW_SIDE).text_color(quiet).child("No matches"));
        let field = field.map(|field| {
            h_flex()
                .h(theme::PALETTE_FIELD)
                .px(theme::TIGHT + theme::CLOSE)
                .gap(theme::CLOSE)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(Icon::new(IconName::Search).with_size(theme::ICON).flex_none().text_color(quiet))
                .child(Input::new(&field.input).appearance(false).text_size(theme::BODY).flex_1().min_w_0().px_0())
        });
        let this = cx.entity();
        let list = v_flex()
            .id(("choices", level))
            .p(theme::TIGHT)
            .map(|d| match &still {
                Some((_, rows)) => {
                    let line = theme::NAV_ROW + px(2.);
                    let least = line * 4. + theme::TIGHT * 2.;
                    let most = (most_high - line * *rows as f32).max(least);
                    d.min_h(least).max_h(most).when(least_high > px(0.), |d| d.h(least_high))
                }
                None => d.max_h(most_high).min_h(least_high),
            })
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .children(drawn)
            .children(none);
        let still = still.map(|(list, _)| list.border_b_1().border_color(cx.theme().border));
        let list = v_flex().children(still).children(field).child(
            div()
                .relative()
                .child(list)
                .child(parts::fades(&scroll, cx.theme().popover, theme::SURFACE_RADIUS))
                .vertical_scrollbar(&scroll),
        );
        floating(list, cx)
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
        if let Some(field) = &mut self.field {
            let drawn = self.scrolls.get(field.path.len()).map_or(px(0.), |list| list.bounds().size.height);
            field.high = field.high.max(drawn);
        }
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
            // The arrows belong to the words in the field, and to the menu where those end.
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| {
                let Some((level, _)) = this.finds() else { return };
                if this.keyed() > level || this.typed(level, cx).is_empty() {
                    cx.stop_propagation();
                    this.leave(cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| {
                let end = this.field.as_ref().is_some_and(|field| {
                    let input = field.input.read(cx);
                    input.cursor() == input.value().len()
                });
                if end {
                    cx.stop_propagation();
                    this.enter(cx);
                }
            }))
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

pub fn menu_row<T: Styled>(row: T) -> T {
    row.h(theme::NAV_ROW).my(px(1.)).px(theme::CLOSE).py_0().rounded(ROW_RADIUS)
}

fn light(loses: bool, cx: &App) -> Hsla {
    if loses { theme::danger(cx.theme()).opacity(theme::RED_LIGHT) } else { cx.theme().sidebar_accent }
}
