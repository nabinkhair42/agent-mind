//! Sizes and states are those of Tallwatch, on top of the kit's controls. What each color means stands in
//! docs/design.md.

mod toast;

use super::{Back, icons, secret};
use crate::theme;
use agentmind_desktop::app::Tokens;
use agentmind_desktop::board::Column;
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::words;
use gpui_kit::base::ElementExt;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{AlertDialog, DialogEntrance};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
pub use toast::{Toast, keep_clear};

fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let button =
        Button::new(id).small().label(label).h(theme::BUTTON).px(theme::BUTTON_SIDE).font_weight(FontWeight::MEDIUM);
    button.active(|pressed| pressed.top(px(1.)))
}

/// The one thing that a page is for, in blue. At most one of them can be seen at a time.
pub fn main(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).primary().shadow_xs()
}

pub fn normal(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).secondary()
}

/// Only words until the pointer is on it: a way to another page, not an action.
pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).ghost().font_weight(FontWeight::NORMAL)
}

/// The same at the left and the right of a row, over what stands so far beyond its ends.
pub fn fade_sides(left: Pixels, right: Pixels, ground: Hsla) -> impl Iterator<Item = Div> {
    let fade = |angle: f32| {
        div().absolute().top_0().h_full().w(theme::TAB_FADE).bg(linear_gradient(
            angle,
            linear_color_stop(ground, 0.),
            linear_color_stop(ground.opacity(0.), 1.),
        ))
    };
    let left = (left > px(0.5)).then(|| fade(90.).left_0());
    left.into_iter().chain((right > px(0.5)).then(|| fade(270.).right_0()))
}

/// What is scrolled away fades, as with Tallwatch's `scroll-fade`. `ground` is the color behind the list. Stands after
/// it in the same place, because the list knows how far it is scrolled only once it was painted.
pub fn fades<S: ScrollbarHandle + Clone>(scroll: &S, ground: Hsla, round: Pixels) -> impl IntoElement + use<S> {
    let scroll = scroll.clone();
    let paint = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let above = -scroll.offset().y;
        let below = scroll.content_size().height - scroll.viewport_bounds().size.height - above;
        // A field to search in can stand above the rows.
        paint_fades(area.intersect(&scroll.viewport_bounds()), (above, below), ground, round, window);
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

/// `hidden` is how much is scrolled away above and below.
pub fn paint_fades(area: Bounds<Pixels>, hidden: (Pixels, Pixels), ground: Hsla, round: Pixels, window: &mut Window) {
    let mut edge = |hidden: Pixels, top: bool| {
        // It grows with the first pixels, so nothing jumps.
        let high = theme::SCROLL_FADE.min(hidden);
        if high >= px(1.) {
            let y = if top { area.top() } else { area.bottom() - high };
            let away = linear_color_stop(ground.opacity(0.), 1.);
            let color = linear_gradient(if top { 180. } else { 0. }, linear_color_stop(ground, 0.), away);
            let round = round.min(high);
            let corners = if top {
                Corners { top_left: round, top_right: round, ..Corners::default() }
            } else {
                Corners { bottom_left: round, bottom_right: round, ..Corners::default() }
            };
            let edge = Bounds::new(point(area.left(), y), size(area.size.width, high));
            window.paint_quad(fill(edge, color).corner_radii(corners));
        }
    };
    edge(hidden.0, true);
    edge(hidden.1, false);
}

/// Only an icon. Its name is the tooltip, and what a screen reader says.
pub fn icon(id: impl Into<ElementId>, icon: impl Into<Icon>, name: impl Into<SharedString>) -> Button {
    let name = name.into();
    untold(id, icon, name.clone()).tooltip(name)
}

/// The same without the tooltip, for `keyed`.
pub fn untold(id: impl Into<ElementId>, icon: impl Into<Icon>, name: impl Into<SharedString>) -> Button {
    Button::new(id)
        .ghost()
        .size(theme::BUTTON)
        .rounded(theme::RADIUS)
        .icon(icon.into().with_size(theme::ICON))
        .accessibility_label(name)
}

pub fn cap(face: impl IntoElement, cx: &App) -> Div {
    let theme = cx.theme();
    let cap = h_flex()
        .flex_none()
        .h(theme::KEY)
        .min_w(theme::KEY)
        .px(theme::TIGHT)
        .justify_center()
        .rounded(theme::SMALL_RADIUS);
    let cap = cap
        .border_1()
        .border_color(theme.sidebar_accent)
        .bg(theme.popover)
        .font_weight(FontWeight::MEDIUM)
        .text_size(theme::SMALL)
        .line_height(px(16.));
    cap.text_color(theme.muted_foreground).when(!theme.is_dark(), |d| d.shadow_xs()).child(face)
}

fn faces(keys: &Keystroke) -> Vec<String> {
    let held = &keys.modifiers;
    let held = [(held.control, "ctrl"), (held.alt, "alt"), (held.shift, "shift"), (held.platform, "cmd")];
    let all = held.into_iter().filter(|(held, _)| *held).map(|(_, name)| name).chain([keys.key.as_str()]);
    all.map(|key| {
        if key == "escape" { "Esc".into() } else { Kbd::format(&Keystroke { key: key.into(), ..Keystroke::default() }) }
    })
    .collect()
}

pub fn caps(keys: &Keystroke, cx: &App) -> Div {
    let face = |face: String| match face.as_str() {
        "⏎" => cap(Icon::new(assets::IconName::CornerDownLeft).with_size(theme::MARK), cx),
        // The sign of the letters hangs at the top of the cap.
        "⌃" => cap(Icon::new(IconName::ChevronUp).with_size(theme::MARK), cx),
        "↑" => cap(Icon::new(IconName::ArrowUp).with_size(theme::MARK), cx),
        "↓" => cap(Icon::new(IconName::ArrowDown).with_size(theme::MARK), cx),
        _ => cap(face, cx),
    };
    h_flex().flex_none().gap(px(2.)).children(faces(keys).into_iter().map(face))
}

/// The keys that do this. Of several the last one counts.
pub fn keys(action: &dyn Action, cx: &App) -> Option<Keystroke> {
    let bindings = cx.key_bindings();
    let bindings = bindings.borrow();
    let key = bindings.bindings_for_action(action).last()?.keystrokes().first()?;
    Some(Keystroke { modifiers: *key.modifiers(), key: key.key().into(), key_char: None })
}

/// A button without a tooltip of its own, and one that also shows the keys that do the same.
pub fn keyed(button: impl IntoElement, words: impl Into<SharedString>, action: &dyn Action, cx: &App) -> Stateful<Div> {
    let (words, keys) = (words.into(), keys(action, cx));
    above(div().id(words.clone()).flex_none().child(button), move || {
        let (words, keys) = (words.clone(), keys.clone());
        Tooltip::element(move |_, cx| {
            h_flex()
                .gap(theme::CLOSE)
                .child(div().min_w_0().child(words.clone()))
                .children(keys.as_ref().map(|keys| caps(keys, cx)))
        })
        .max_w(theme::DIALOG_WIDTH)
        .pr(theme::TIGHT)
    })
}

/// A tooltip right above a part, in the middle: at the pointer it would lie over the text. In the top row it stands
/// below.
pub fn above(part: Stateful<Div>, tip: impl Fn() -> Tooltip + 'static) -> Stateful<Div> {
    let place = Rc::new(Cell::new(Bounds::default()));
    let now = place.clone();
    part.on_prepaint(move |bounds, _, _| now.set(bounds)).tooltip(move |window, cx| {
        let (tip, part) = (tip().m(px(0.)).build(window, cx), place.get());
        cx.new(|_| Outside { tip, part }).into()
    })
}

struct Outside {
    tip: AnyView,
    part: Bounds<Pixels>,
}

impl Render for Outside {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let below = self.part.top() < theme::HEADER;
        let at = if below {
            self.part.bottom_center() + point(px(0.), theme::TIGHT)
        } else {
            self.part.top_center() - point(px(0.), theme::TIGHT)
        };
        let place = anchored().anchor(if below { Anchor::TopCenter } else { Anchor::BottomCenter }).position(at);
        div().child(place.snap_to_window_with_margin(theme::CLOSE).child(self.tip.clone()))
    }
}

/// Around a box or a part of a text that has the keyboard, and around a box that files are held over.
pub fn outline(cx: &App) -> BoxShadow {
    BoxShadow {
        color: cx.theme().ring,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.5),
        inset: false,
    }
}

/// What a click opens and is no button, such as a file named in a text: Tab comes to it too, and Enter does what the
/// click does. A click leaves the keyboard where the person writes.
pub fn reached<E: StatefulInteractiveElement>(part: E, cx: &App) -> E {
    part.tab_index(0)
        .key_context("Opens")
        .focus_visible(|part| part.shadow(vec![outline(cx)]))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

/// The ring around a page that has the keyboard itself, to scroll it.
pub fn ringed(focus: &FocusHandle, window: &Window, cx: &App) -> Option<Div> {
    let ringed = focus.is_focused(window) && window.last_input_was_keyboard();
    ringed.then(|| div().absolute().inset_0().border_1().border_color(cx.theme().ring))
}

/// The one row above something that was opened from a list: the way back, what it is, and what stands at its end. Only
/// the title gives way. `about` says more in its tooltip, and `within` stands beside it while there is room.
pub fn opened(
    back: Option<(&'static str, Button)>,
    title: &str,
    about: String,
    within: Option<Div>,
    end: impl IntoElement,
    cx: &App,
) -> Div {
    let whole = SharedString::from(title.to_string());
    let back = back.map(|(words, button)| keyed(button.size(theme::SMALL_BUTTON), words, &Back, cx));
    let lone = back.is_none();
    let name = div().min_w_0().font_weight(FontWeight::MEDIUM).child(secret::line(
        "opened",
        title.lines().next().unwrap_or_default(),
        cx,
    ));
    let name = h_flex()
        .id("opened-title")
        .role(Role::Heading)
        .aria_label(whole.clone())
        .flex_1()
        .min_w_0()
        .gap(theme::CLOSE)
        .child(name)
        .children(within);
    let name = name.tooltip(move |window, cx| {
        let (whole, about) = (whole.clone(), about.clone());
        let tip = Tooltip::element(move |_, cx| {
            let about = (!about.is_empty()).then(|| {
                div()
                    .text_size(theme::SMALL)
                    .text_color(cx.theme().muted_foreground)
                    .font_features(theme::numbers())
                    .child(about.clone())
            });
            v_flex().py(px(2.)).gap(px(2.)).child(whole.clone()).children(about)
        });
        tip.max_w(theme::DIALOG_WIDTH).build(window, cx)
    });
    let row = h_flex()
        .flex_none()
        .w_full()
        .h(theme::PANEL_HEADER)
        .pl(if lone { theme::PANEL_SIDE } else { theme::ROW_SIDE })
        .pr(theme::NEAR)
        .gap(theme::TIGHT)
        .text_size(theme::BODY);
    row.border_b_1()
        .border_color(cx.theme().border)
        .children(back)
        .child(name)
        .child(div().flex_none().pl(theme::CLOSE).child(end))
}

pub fn back(
    words: &'static str,
    back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Option<(&'static str, Button)> {
    Some((words, untold("back", IconName::ChevronLeft, words).on_click(back)))
}

/// A question before something happens, with `verb` on its button. It comes in the middle of the window and does not
/// move.
pub fn asking(
    alert: AlertDialog,
    title: impl Into<SharedString>,
    about: impl Into<SharedString>,
    verb: &'static str,
    cx: &App,
) -> AlertDialog {
    alert
        .title(title.into())
        .description(about.into())
        .confirm()
        .ok_text(verb)
        .width(theme::QUESTION)
        .centered()
        .entrance(DialogEntrance::Fade)
        .p(theme::PAGE)
        .rounded(theme::CARD_RADIUS)
        .bg(cx.theme().popover)
}

/// Asks for another name than `now`. `hint` stands there without one.
pub fn ask_for_name(
    title: &'static str,
    about: &'static str,
    (now, hint): (String, SharedString),
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(now));
    let (first, done) = (Cell::new(true), Rc::new(done));
    window.open_alert_dialog(cx, move |alert, window, cx| {
        if first.replace(false) {
            name.update(cx, |name, cx| {
                name.focus(window, cx);
                name.select_all(window, cx);
            });
        }
        let (written, done) = (name.clone(), done.clone());
        asking(alert, title, about, "Rename", cx).child(Input::new(&name).aria_label("Name")).on_ok(
            move |_, window, cx| {
                let name = written.read(cx).value().to_string();
                done(name, window, cx);
                true
            },
        )
    });
}

/// The same before something is gone for good. Its button is red.
pub fn asking_to_lose(
    alert: AlertDialog,
    title: impl Into<SharedString>,
    about: impl Into<SharedString>,
    verb: &'static str,
    cx: &App,
) -> AlertDialog {
    asking(alert, title, about, verb, cx).ok_variant(ButtonVariant::Danger)
}

pub fn small(button: Button) -> Button {
    button.h(theme::SMALL_BUTTON).rounded(theme::MENU_ROW_RADIUS)
}

/// A button that starts something. While that runs, its icon is a spinner of the same size, and it cannot be pressed
/// again.
pub fn starts(button: Button, icon: impl Into<Icon>, running: bool) -> Button {
    // An icon has more space of its own than a letter. The button would cut off what is moved out of its content.
    let button = button.pl(theme::BUTTON_SIDE - px(2.));
    if running { button.icon(turning(IconName::LoaderCircle.into())).loading(true) } else { button.icon(icon.into()) }
}

fn turning(icon: Icon) -> Spinner {
    Spinner::new().icon(icon).ease(linear)
}

/// Something runs. It stands still when the system asks for less motion.
pub fn spinner(size: Pixels, color: Hsla) -> Spinner {
    turning(IconName::LoaderCircle.into()).with_size(size).color(color)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Lit {
    /// Like the others, while nobody is in the list.
    No,
    Pointed,
    Ringed,
}

impl Lit {
    pub fn of(focus: &FocusHandle, pointed: bool, window: &Window) -> Self {
        if focus.is_focused(window) && window.last_input_was_keyboard() {
            Self::Ringed
        } else if pointed {
            Self::Pointed
        } else {
            Self::No
        }
    }
}

/// A line of a conversation that can be pressed. Its words stand where those of the other lines do.
pub fn line_button(id: impl Into<ElementId>) -> Button {
    Button::new(id).ghost().small().max_w_full().ml(-theme::CLOSE).px(theme::CLOSE)
}

pub fn chevron(open: bool) -> Icon {
    Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).with_size(theme::BODY).flex_none()
}

/// Tells the view how wide this is, when that is no longer `width`. The view is drawn again with the next frame.
pub fn measured<E: ElementExt, V: 'static>(
    page: E,
    width: Pixels,
    cx: &Context<V>,
    tell: impl FnOnce(&mut V, Pixels, &mut Context<V>) + 'static,
) -> E {
    let view = cx.entity();
    page.on_prepaint(move |bounds, window, _| {
        if bounds.size.width != width {
            window.on_next_frame(move |_, cx| {
                view.update(cx, |this, cx| {
                    tell(this, bounds.size.width, cx);
                    cx.notify();
                })
            });
        }
    })
}

/// What a state means for the person. Each has one color, and that color means nothing else.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    /// It waits for this person, or there is something new for them. Blue.
    You,
    /// It goes on by itself. Grey, and a light moves in it.
    Busy,
    /// It worked, or it can be reached. Green.
    Good,
    /// It failed. Red.
    Bad,
    /// Nothing happens, and nothing has to be done. Grey.
    Calm,
}

impl Tone {
    pub fn of(session: &Session) -> Self {
        match Column::of(session) {
            Column::NeedsYou if session.needs_you.is_some() => Self::You,
            Column::NeedsYou => Self::Bad,
            // The session itself can wait while its agents work.
            Column::Working => Self::Busy,
            _ if words::broke(session) => Self::Bad,
            _ if session.state == State::Looking => Self::Busy,
            _ => Self::Calm,
        }
    }

    pub fn color(self, theme: &Theme) -> Hsla {
        match self {
            Self::You => theme.link,
            Self::Good => theme::added(theme),
            Self::Bad => theme::danger(theme),
            Self::Busy | Self::Calm => theme.muted_foreground,
        }
    }
}

/// The sign of a state: a dot, or the mark of an agent that works. Its word stands beside it or in a tooltip.
pub fn sign(tone: Tone, cx: &App) -> AnyElement {
    let color = tone.color(cx.theme());
    match tone {
        Tone::Busy => icons::works(theme::SMALL_ICON, color).into_any_element(),
        _ => div().flex_none().size(theme::DOT).rounded_full().bg(color).into_any_element(),
    }
}

pub fn tokens(name: &'static str, tokens: &Tokens, cx: &App) -> Div {
    let kinds = words::token_kinds(tokens).into_iter().map(|(kind, n)| amount(kind, n, cx));
    v_flex()
        .w(theme::TOKENS_CARD)
        .gap(theme::TIGHT)
        .child(amount(name, tokens.total(), cx).font_weight(FontWeight::MEDIUM))
        .children(kinds)
}

fn amount(name: &'static str, n: i64, cx: &App) -> Div {
    let words = div().min_w_0().truncate().text_color(cx.theme().muted_foreground).child(name);
    h_flex().justify_between().gap(theme::APART).child(words).child(short(name, n))
}

/// A short number of tokens. The whole one is for a screen reader.
pub fn short(id: impl Into<ElementId>, n: i64) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Image)
        .aria_label(words::all_tokens(n))
        .flex_none()
        .font_features(theme::numbers())
        .child(words::tokens(n))
}

/// Millionths of a dollar.
pub fn money(id: impl Into<ElementId>, n: i64) -> Stateful<Div> {
    div().id(id).flex_none().font_features(theme::numbers()).child(words::money(n))
}

pub fn badge(tone: Tone, word: impl Into<SharedString>, cx: &App) -> Div {
    let (theme, color) = (cx.theme(), tone.color(cx.theme()));
    h_flex()
        .flex_none()
        .max_w_full()
        .h(theme::BADGE)
        .px(theme::ROW_SIDE)
        .gap(px(5.))
        .rounded(theme::SMALL_RADIUS)
        .bg(theme::tint(color))
        .text_size(theme::SMALL)
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::on_tint(color, theme))
        .child(sign(tone, cx))
        .child(div().min_w_0().truncate().child(word.into()))
}

/// A wait shorter than this shows nothing, because a shape that only flashes by is worse than none.
const MOMENT: Duration = Duration::from_millis(150);

/// The shape of what loads, once that takes longer than a moment. `id` stays the same for as long as it is one wait.
pub fn shape(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
    draw: impl FnOnce(&App) -> AnyElement,
) -> AnyElement {
    let late = window.use_keyed_state(id, cx, |_, cx| {
        cx.spawn(async move |late, cx| {
            cx.background_executor().timer(MOMENT).await;
            let _ = late.update(cx, |late, cx| {
                *late = true;
                cx.notify();
            });
        })
        .detach();
        false
    });
    if *late.read(cx) { draw(cx) } else { div().size_full().into_any_element() }
}

/// One quiet line below a list that is not the whole of it.
pub fn foot(words: &'static str, cx: &App) -> Stateful<Div> {
    div()
        .id("foot")
        .role(Role::Status)
        .flex_none()
        .px(theme::APART)
        .py(px(10.))
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(words)
}

/// One bar of such a shape, in the place of a line of text. It fades in and out quietly, and stands still when the
/// system asks for less motion.
pub fn bar(width: impl Into<DefiniteLength>, cx: &App) -> Skeleton {
    Skeleton::new().w(width.into()).h(theme::CLOSE).rounded(theme::SMALL_RADIUS).bg(cx.theme().sidebar_accent)
}

pub fn block(height: Pixels, corners: Pixels, cx: &App) -> Skeleton {
    Skeleton::new().h(height).rounded(corners).bg(cx.theme().muted)
}

#[cfg(test)]
mod tests;
