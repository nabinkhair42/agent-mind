//! All pictures of a conversation. Only the one in front and its two neighbors are read.

use super::files::{Place, Spot, Which, Whose};
use super::picture::{Shot, fit};
use super::popup::At;
use super::{buttons_at_right, icons, parts, secret};
use crate::theme;
use gpui_kit::base::{POPUP_PRIORITY, layer_priority};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::{Disableable as _, Icon, IconName, TitleBar, WindowExt as _, h_flex, window_paddings};
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// After so long without a move of the wheel, another swipe begins.
const REST: Duration = Duration::from_millis(200);

#[cfg_attr(windows, expect(clippy::large_enum_variant, reason = "nearly all of them are pictures"))]
enum Slot {
    One {
        which: Which,
        shot: Shot,
        seen: Seen,
    },
    /// The other device is asked for the pictures before this message.
    Ask(i64),
    /// It did not answer, so nobody knows how many there are.
    Unknown,
}

enum Seen {
    No,
    /// At most one at a time. Without the task it would end.
    Reading(#[expect(dead_code, reason = "it is only held")] Task<()>),
    Yes(Arc<RenderImage>),
    Gone(SharedString),
}

impl From<Place> for Slot {
    fn from(place: Place) -> Self {
        match place {
            Place::Shot(which, shot) => Self::One { which, shot, seen: Seen::No },
            Place::Ask(message) => Self::Ask(message),
        }
    }
}

pub struct Gallery {
    /// The place in a conversation, whose other pictures are looked for. None when all are there from the start.
    spot: Option<Spot>,
    /// In the order of the conversation. Until that is known, only the one that was opened.
    slots: Vec<Slot>,
    /// Always a picture.
    at: usize,
    whole: bool,
    asking: Task<()>,
    menu: Entity<At>,
    /// A press closes only the menu when it is open.
    in_menu: bool,
    /// How far this swipe went, until it showed another picture.
    swipe: Option<Pixels>,
    moved: Instant,
    focus: FocusHandle,
}

impl Gallery {
    pub fn open(shot: Shot, spot: Spot, which: Which, window: &mut Window, cx: &mut App) -> Entity<Self> {
        Self::show(vec![Slot::One { which, shot, seen: Seen::No }], 0, Some(spot), window, cx)
    }

    /// These and no others, such as those of a message that waits.
    pub fn of(shots: Vec<Shot>, at: usize, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let slot = |(ix, shot)| Slot::One { which: Which::Of(Whose::Message(0), ix), shot, seen: Seen::No };
        Self::show(shots.into_iter().enumerate().map(slot).collect(), at, None, window, cx)
    }

    /// `at` is one of the `slots`.
    fn show(slots: Vec<Slot>, at: usize, spot: Option<Spot>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let view = cx.new(|cx| {
            // The window forgets them only when it is told.
            cx.on_release(|this: &mut Self, cx| {
                for slot in &mut this.slots {
                    slot.let_go(None, cx);
                }
            })
            .detach();
            let mut this = Self {
                whole: spot.is_none(),
                spot,
                slots,
                at,
                asking: Task::ready(()),
                menu: cx.new(|_| At::default()),
                in_menu: false,
                swipe: None,
                moved: Instant::now(),
                focus: cx.focus_handle(),
            };
            this.read_near(window, cx);
            this.read_order(window, cx);
            this
        });
        let (focus, shown) = (view.read(cx).focus.clone(), view.clone());
        // The dialog is empty. It keeps the keyboard, closes with Escape and holds off the shortcuts of the page.
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .overlay(false)
                .entrance(DialogEntrance::None)
                .close_button(false)
                .w(px(0.))
                .min_h_0()
                .p_0()
                .border_0()
                .bg(transparent_black())
                .shadow(Vec::new())
                .child(view.clone())
        });
        focus.focus(window, cx);
        shown
    }

    fn read_order(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(spot) = self.spot.clone() else { return };
        self.asking = cx.spawn_in(window, async move |this, cx| {
            // Without it the picture stands there alone.
            let Ok(places) = cx.background_spawn(async move { spot.all() }).await else { return };
            let _ = this.update_in(cx, |this, window, cx| this.arrange(places, window, cx));
        });
    }

    fn arrange(&mut self, places: Vec<Place>, window: &mut Window, cx: &mut Context<Self>) {
        let mut slots: Vec<Slot> = places.into_iter().map(Slot::from).collect();
        let Slot::One { which, .. } = &self.slots[self.at] else { return };
        let Some(message) = self.spot.as_ref().map(|spot| spot.message) else { return };
        // One that came back on another device is found once that was asked. Until then it stands behind the question.
        let known = slots.iter().position(|slot| slot.is(which));
        let asks = slots.iter().position(|slot| matches!(slot, Slot::Ask(of) if *of == message));
        let asks = asks.filter(|_| matches!(which, Which::Of(Whose::Step(_), _)));
        let Some(at) = known.or(asks.map(|ix| ix + 1)) else { return };
        let own = self.slots.swap_remove(self.at);
        if known.is_some() {
            slots[at] = own
        } else {
            slots.insert(at, own)
        }
        (self.slots, self.at, self.whole) = (slots, at, true);
        self.read_near(window, cx);
        self.ask(window, cx);
        cx.notify();
    }

    fn ask(&mut self, window: &Window, cx: &mut Context<Self>) {
        let asks = self.slots.iter().enumerate();
        let asks =
            asks.filter_map(|(ix, slot)| if let Slot::Ask(message) = slot { Some((ix, *message)) } else { None });
        let Some((_, message)) = asks.min_by_key(|(ix, _)| ix.abs_diff(self.at)) else { return };
        let Some(spot) = self.spot.clone() else { return };
        self.asking = cx.spawn_in(window, async move |this, cx| {
            let found = cx.background_spawn(async move { spot.ask(message) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.answered(message, found.ok(), window, cx);
                this.ask(window, cx);
            });
        });
    }

    fn answered(&mut self, message: i64, found: Option<Vec<Place>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.slots.iter().position(|slot| matches!(slot, Slot::Ask(of) if *of == message)) else {
            return;
        };
        match found {
            Some(places) => {
                let mut new: Vec<Slot> = places.into_iter().map(Slot::from).collect();
                let count = new.len();
                let own = match &self.slots[self.at] {
                    Slot::One { which, .. } => new.iter().position(|slot| slot.is(which)),
                    _ => None,
                };
                if let Some(own) = own {
                    new[own] = self.slots.remove(self.at);
                    self.at = ix + own;
                } else if ix < self.at {
                    self.at = self.at + count - 1;
                }
                self.slots.splice(ix..ix + 1, new);
            }
            // It is away, and would not answer the other questions either.
            None => {
                self.slots.iter_mut().filter(|slot| matches!(slot, Slot::Ask(_))).for_each(|slot| *slot = Slot::Unknown)
            }
        }
        self.read_near(window, cx);
        cx.notify();
    }

    fn beside(&self, from: usize, by: isize) -> Option<usize> {
        let mut ix = from;
        loop {
            ix = ix.checked_add_signed(by)?;
            match self.slots.get(ix)? {
                Slot::One { .. } => return Some(ix),
                Slot::Ask(_) => return None,
                Slot::Unknown => {}
            }
        }
    }

    fn read_near(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let near = [Some(self.at), self.beside(self.at, 1), self.beside(self.at, -1)];
        for (ix, slot) in self.slots.iter_mut().enumerate() {
            if !near.contains(&Some(ix)) {
                slot.let_go(Some(window), cx);
            }
        }
        if self.slots.iter().any(|slot| matches!(slot, Slot::One { seen: Seen::Reading(_), .. })) {
            return;
        }
        for ix in near.into_iter().flatten() {
            let Slot::One { shot, seen: seen @ Seen::No, .. } = &mut self.slots[ix] else { continue };
            let load = shot.load();
            *seen = Seen::Reading(cx.spawn_in(window, async move |this, cx| {
                let read = cx.background_spawn(async move { load() }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let reading = this.slots.iter_mut().find_map(|slot| match slot {
                        Slot::One { seen: seen @ Seen::Reading(_), .. } => Some(seen),
                        _ => None,
                    });
                    if let Some(seen) = reading {
                        *seen = read.map_or_else(|why| Seen::Gone(why.into()), Seen::Yes);
                    }
                    this.read_near(window, cx);
                    cx.notify();
                });
            }));
            return;
        }
    }

    fn go(&mut self, to: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = to {
            self.at = to;
            self.read_near(window, cx);
            cx.notify();
        }
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.go(self.beside(self.at, by), window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() || self.menu.read(cx).is_open() {
            return;
        }
        let last = |by| std::iter::successors(self.beside(self.at, by), |ix| self.beside(*ix, by)).last();
        let to = match event.keystroke.key.as_str() {
            "left" => self.beside(self.at, -1),
            "right" => self.beside(self.at, 1),
            "home" => last(-1),
            "end" => last(1),
            _ => return,
        };
        cx.stop_propagation();
        self.go(to, window, cx);
    }

    /// One picture for each swipe to the side, however far it goes on by itself.
    fn swiped(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.touch_phase == TouchPhase::Started || self.moved.elapsed() > REST {
            self.swipe = Some(px(0.));
        }
        self.moved = Instant::now();
        let by = event.delta.pixel_delta(theme::APART);
        let Some(far) = self.swipe.as_mut().filter(|_| by.x.abs() > by.y.abs()) else { return };
        *far += by.x;
        let far = *far;
        if far.abs() >= theme::SWIPE {
            self.swipe = None;
            self.step(if far > px(0.) { -1 } else { 1 }, window, cx);
        }
    }

    /// "66 of 98", or only "66" while nobody knows how many follow, and nothing before that.
    fn count(&self) -> String {
        let count = |slots: &[Slot]| {
            slots.iter().all(|slot| matches!(slot, Slot::One { .. })).then_some(slots.len()).filter(|_| self.whole)
        };
        match (count(&self.slots[..=self.at]), count(&self.slots)) {
            (_, Some(1)) | (None, _) => String::new(),
            (Some(at), Some(all)) => format!("{at} of {all}"),
            (Some(at), None) => at.to_string(),
        }
    }
}

impl Slot {
    fn is(&self, other: &Which) -> bool {
        matches!(self, Self::One { which, .. } if which.is(other))
    }

    fn let_go(&mut self, window: Option<&mut Window>, cx: &mut App) {
        if let Self::One { seen, .. } = self
            && let Seen::Yes(image) = std::mem::replace(seen, Seen::No)
        {
            cx.drop_image(image, window);
        }
    }
}

fn button(id: &'static str, icon: IconName, name: &'static str, off: bool, cx: &App) -> Button {
    let icon = Icon::new(icon).text_color(theme::on_picture().opacity(if off { 0.35 } else { 1. }));
    let look = ButtonCustomVariant::new(cx)
        .foreground(theme::on_picture())
        .hover(white().opacity(0.12))
        .active(white().opacity(0.2));
    parts::icon(id, icon, name).custom(look).disabled(off)
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = window_paddings(window);
        let view = window.viewport_size() - size(frame.left + frame.right, frame.top + frame.bottom);
        let room = view.map(|side| (side - theme::HEADER * 2.).max(px(1.)));
        let fits = |image: &RenderImage| fit(image.size(0).map(|side| px(side.0 as f32)), room);
        let Slot::One { shot, seen, .. } = &self.slots[self.at] else { return div().into_any_element() };
        let (name, count) = (shot.name.clone(), self.count());
        let label = if count.is_empty() { name.clone() } else { format!("{name}, {count}").into() };
        let picture = match seen {
            Seen::Yes(image) => {
                let fits = fits(image);
                let place = div().id("larger").role(Role::Image).aria_label(label.clone()).test_support().occlude();
                shot.clone()
                    .menu(place.w(fits.width).h(fits.height), Some(self.menu.clone()))
                    .child(img(image.clone()).size_full().rounded(theme::SMALL_RADIUS))
                    .into_any_element()
            }
            Seen::Gone(why) => {
                let words = div().id("gone").role(Role::Status).text_center().child(why.clone());
                words.max_w(room.width).test_support().into_any_element()
            }
            Seen::No | Seen::Reading(_) => parts::shape("reading", window, cx, |_| {
                let mark = icons::works(theme::WIDE, theme::on_picture());
                h_flex().size_full().justify_center().child(mark).into_any_element()
            }),
        };
        let peeks = [-1, 1].into_iter().filter_map(|by| {
            let Slot::One { seen: Seen::Yes(image), .. } = &self.slots[self.beside(self.at, by)?] else { return None };
            let size = fits(image);
            let away = theme::PICTURE_PEEK - size.width;
            let peek = div().id(("peek", (by + 1) as usize)).absolute().top((view.height - size.height) / 2.);
            let peek = if by < 0 { peek.left(away) } else { peek.right(away) };
            let peek = peek.w(size.width).h(size.height).opacity(theme::PEEK_STRENGTH).occlude().cursor_pointer();
            let peek = peek.on_click(cx.listener(move |this, _, window, cx| this.step(by, window, cx)));
            Some(peek.child(img(image.clone()).size_full().rounded(theme::SMALL_RADIUS)))
        });
        let peeks: Vec<_> = peeks.collect();
        let arrow = |id, icon: IconName, name, by: isize| {
            button(id, icon, name, self.beside(self.at, by).is_none(), cx)
                .on_click(cx.listener(move |this, _, window, cx| this.step(by, window, cx)))
        };
        let through = (self.whole && self.slots.len() > 1).then(|| {
            h_flex()
                .occlude()
                .gap(theme::CLOSE)
                .child(arrow("previous-picture", IconName::ArrowLeft, "Previous picture", -1))
                .child(
                    div()
                        .id("count")
                        .role(Role::Status)
                        .aria_label(label)
                        .test_support()
                        .min_w(theme::PICTURE_COUNT)
                        .text_center()
                        .font_features(theme::numbers())
                        .child(count),
                )
                .child(arrow("next-picture", IconName::ArrowRight, "Next picture", 1))
        });
        // Not beside the cross of the window itself.
        let corner = if buttons_at_right(window, cx) { theme::HEADER } else { (theme::HEADER - theme::BUTTON) / 2. };
        let cross = button("close-pictures", IconName::Close, "Close", false, cx)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let shade = |angle: f32| {
            let ground = linear_gradient(
                angle,
                linear_color_stop(theme::behind_picture(), 0.4),
                linear_color_stop(transparent_black(), 1.),
            );
            div().absolute().left_0().w_full().h(theme::HEADER).bg(ground)
        };
        let foot = || h_flex().absolute().bottom_0().h(theme::HEADER);
        let whole = div()
            .id("pictures")
            .key_context("Pictures")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::swiped))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.in_menu = this.menu.read(cx).is_open()))
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.in_menu {
                    window.close_dialog(cx);
                }
            }))
            .occlude()
            .relative()
            .overflow_hidden()
            .w(view.width)
            .h(view.height)
            .bg(theme::behind_picture())
            .text_size(theme::BODY)
            .text_color(theme::on_picture())
            .child(shade(180.).top_0())
            .child(shade(0.).bottom_0())
            .children(peeks)
            .child(h_flex().absolute().inset_0().justify_center().child(picture))
            .child(foot().left_0().pl(theme::APART).max_w((view.width - theme::PICTURES_NAV) / 2.).child(secret::line(
                "picture-name",
                &name,
                cx,
            )))
            .children(through.map(|through| foot().w_full().justify_center().child(through)))
            // The window can be moved, and on Windows and Linux it keeps its own buttons.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .w_full()
                    .child(TitleBar::new().h(theme::HEADER).bg(transparent_black()).border_b_0()),
            )
            .child(div().absolute().top(corner).right(theme::NEAR).occlude().child(cross))
            .child(self.menu.clone());
        let place = anchored().position(point(frame.left, frame.top)).child(whole);
        deferred(place).with_priority(layer_priority(POPUP_PRIORITY)).into_any_element()
    }
}

#[cfg(test)]
mod tests;
