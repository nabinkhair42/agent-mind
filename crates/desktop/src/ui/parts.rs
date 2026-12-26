//! The parts that every page shares: buttons, the sign of a state, toasts, and the shapes of what still loads. Their
//! sizes and states are those of Tallwatch, on top of the kit's controls. What each color means stands in docs/design.md.

use super::{Back, icons, secret};
use crate::theme;
use agentmind_desktop::app::Tokens;
use agentmind_desktop::board::Column;
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::words;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{AlertDialog, DialogEntrance};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let button = Button::new(id).small().label(label).h(theme::BUTTON).px(theme::BUTTON_SIDE).font_weight(FontWeight::MEDIUM);
    button.active(|pressed| pressed.top(px(1.)))
}

/// The one thing that a page is for, in blue. At most one of them can be seen at a time.
pub fn main(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).primary().shadow_xs()
}

/// Every other button with words.
pub fn normal(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).secondary()
}

/// Only words until the pointer is on it: a way to another page, not an action.
pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).ghost().font_weight(FontWeight::NORMAL)
}

/// Only an icon. Its name is the tooltip, and what a screen reader says.
pub fn icon(id: impl Into<ElementId>, icon: impl Into<Icon>, name: impl Into<SharedString>) -> Button {
    let name = name.into();
    untold(id, icon, name.clone()).tooltip(name)
}

/// The same without the tooltip, for `keyed`.
pub fn untold(id: impl Into<ElementId>, icon: impl Into<Icon>, name: impl Into<SharedString>) -> Button {
    Button::new(id).ghost().size(theme::BUTTON).rounded(theme::RADIUS).icon(icon.into().with_size(theme::ICON)).accessibility_label(name)
}

/// One key of a shortcut, after Tallwatch's `kbd`.
pub fn cap(face: impl IntoElement, cx: &App) -> Div {
    let theme = cx.theme();
    let cap = h_flex().flex_none().h(theme::KEY).min_w(theme::KEY).px(theme::TIGHT).justify_center().rounded(theme::SMALL_RADIUS);
    let cap = cap.border_1().border_color(theme.sidebar_accent).bg(theme.popover).font_weight(FontWeight::MEDIUM).text_size(theme::SMALL).line_height(px(16.));
    cap.text_color(theme.muted_foreground).when(!theme.is_dark(), |d| d.shadow_xs()).child(face)
}

/// What stands on each key of a shortcut: signs on a Mac, words on Windows and Linux.
fn faces(keys: &Keystroke) -> Vec<String> {
    let held = &keys.modifiers;
    let held = [(held.control, "ctrl"), (held.alt, "alt"), (held.shift, "shift"), (held.platform, "cmd")];
    let all = held.into_iter().filter(|(held, _)| *held).map(|(_, name)| name).chain([keys.key.as_str()]);
    all.map(|key| if key == "escape" { "Esc".into() } else { Kbd::format(&Keystroke { key: key.into(), ..Keystroke::default() }) }).collect()
}

/// A shortcut, with a cap for each key.
pub fn caps(keys: &Keystroke, cx: &App) -> Div {
    let face = |face: String| match face.as_str() {
        "⏎" => cap(Icon::new(assets::IconName::CornerDownLeft).with_size(theme::MARK), cx),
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
        Tooltip::element(move |_, cx| h_flex().gap(theme::CLOSE).child(div().min_w_0().child(words.clone())).children(keys.as_ref().map(|keys| caps(keys, cx)))).max_w(theme::DIALOG_WIDTH).pr(theme::TIGHT)
    })
}

/// A tooltip right above a part, in the middle: at the pointer it would lie over the text. In the top row it stands below.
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
        let at = if below { self.part.bottom_center() + point(px(0.), theme::TIGHT) } else { self.part.top_center() - point(px(0.), theme::TIGHT) };
        let place = anchored().anchor(if below { Anchor::TopCenter } else { Anchor::BottomCenter }).position(at);
        div().child(place.snap_to_window_with_margin(theme::CLOSE).child(self.tip.clone()))
    }
}

/// The one row above something that was opened from a list: the way back, what it is, and what stands at its end. Only the
/// title gives way. `about` says more in its tooltip, and `within` stands beside it while there is room.
pub fn opened(back: Option<(&'static str, Button)>, title: &str, about: String, within: Option<Div>, end: impl IntoElement, cx: &App) -> Div {
    let whole = SharedString::from(title.to_string());
    let back = back.map(|(words, button)| keyed(button.size(theme::SMALL_BUTTON), words, &Back, cx));
    let lone = back.is_none();
    let name = div().min_w_0().font_weight(FontWeight::MEDIUM).child(secret::line("opened", title.lines().next().unwrap_or_default(), cx));
    let name = h_flex().id("opened-title").role(Role::Heading).aria_label(whole.clone()).flex_1().min_w_0().gap(theme::CLOSE).child(name).children(within);
    let name = name.tooltip(move |window, cx| {
        let (whole, about) = (whole.clone(), about.clone());
        let tip = Tooltip::element(move |_, cx| {
            let about = (!about.is_empty()).then(|| div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).font_features(theme::numbers()).child(about.clone()));
            v_flex().py(px(2.)).gap(px(2.)).child(whole.clone()).children(about)
        });
        tip.max_w(theme::DIALOG_WIDTH).build(window, cx)
    });
    let row = h_flex().flex_none().w_full().h(theme::PANEL_HEADER).pl(if lone { theme::PANEL_SIDE } else { theme::ROW_SIDE }).pr(theme::NEAR).gap(theme::TIGHT).text_size(theme::BODY);
    row.border_b_1().border_color(cx.theme().border).children(back).child(name).child(div().flex_none().pl(theme::CLOSE).child(end))
}

/// The arrow of `opened`.
pub fn back(words: &'static str, back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Option<(&'static str, Button)> {
    Some((words, untold("back", IconName::ChevronLeft, words).on_click(back)))
}

/// A question before something happens, with `verb` on its button. It comes in the middle of the window and does not move.
pub fn asking(alert: AlertDialog, title: impl Into<SharedString>, about: impl Into<SharedString>, verb: &'static str, cx: &App) -> AlertDialog {
    alert.title(title.into()).description(about.into()).confirm().ok_text(verb).width(theme::QUESTION).centered().entrance(DialogEntrance::Fade).p(theme::PAGE).rounded(theme::CARD_RADIUS).bg(cx.theme().popover)
}

/// The same before something is gone for good. Its button is red.
pub fn asking_to_lose(alert: AlertDialog, title: impl Into<SharedString>, about: impl Into<SharedString>, verb: &'static str, cx: &App) -> AlertDialog {
    asking(alert, title, about, verb, cx).ok_variant(ButtonVariant::Danger)
}

/// For a row, a sentence or a toast.
pub fn small(button: Button) -> Button {
    button.h(theme::SMALL_BUTTON).rounded(theme::MENU_ROW_RADIUS)
}

/// A button that starts something. While that runs, its icon is a spinner of the same size, and it cannot be pressed again.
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

/// All tokens under one name, and then every kind of them. For a card beside the pointer.
pub fn tokens(name: &'static str, tokens: &Tokens, cx: &App) -> Div {
    let kinds = words::token_kinds(tokens).into_iter().map(|(kind, n)| amount(kind, n, cx));
    v_flex().w(theme::TOKENS_CARD).gap(theme::TIGHT).child(amount(name, tokens.total(), cx).font_weight(FontWeight::MEDIUM)).children(kinds)
}

fn amount(name: &'static str, n: i64, cx: &App) -> Div {
    let words = div().min_w_0().truncate().text_color(cx.theme().muted_foreground).child(name);
    h_flex().justify_between().gap(theme::APART).child(words).child(short(name, n))
}

/// A short number of tokens. The whole one is for a screen reader.
pub fn short(id: impl Into<ElementId>, n: i64) -> Stateful<Div> {
    div().id(id).role(Role::Image).aria_label(words::all_tokens(n)).flex_none().font_features(theme::numbers()).child(words::tokens(n))
}

/// Millionths of a dollar.
pub fn money(id: impl Into<ElementId>, n: i64) -> Stateful<Div> {
    div().id(id).flex_none().font_features(theme::numbers()).child(words::money(n))
}

/// The sign and its word on a soft tint, as wide as they are.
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

/// How long a toast stays that says that something worked.
const STAYS: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(250);

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A short message at the bottom right, for a result that the page does not show. Showing one with the same key changes the
/// one that is there. It goes away by itself only when it says that something worked, and never under the pointer or the
/// keyboard.
pub struct Toast {
    key: SharedString,
    /// Busy, Good or Bad.
    tone: Tone,
    title: SharedString,
    about: SharedString,
    act: Option<(&'static str, Act)>,
    focus: Option<FocusHandle>,
    leaving: Task<()>,
}

/// Those on the screen, and whether the pointer is on one of them.
#[derive(Default)]
struct Toasts {
    all: HashMap<SharedString, WeakEntity<Toast>>,
    pointed: bool,
}

impl Global for Toasts {}

impl Toast {
    pub fn new(key: impl Into<SharedString>, tone: Tone, title: impl Into<SharedString>) -> Self {
        Self { key: key.into(), tone, title: title.into(), about: SharedString::default(), act: None, focus: None, leaving: Task::ready(()) }
    }

    /// What it is about, or why it failed.
    pub fn about(mut self, words: impl Into<SharedString>) -> Self {
        self.about = words.into();
        self
    }

    /// The one thing that can be done about it. It also closes the toast.
    pub fn act(mut self, verb: &'static str, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.act = Some((verb, Rc::new(act)));
        self
    }

    pub fn show(mut self, window: &mut Window, cx: &mut App) {
        let key = self.key.clone();
        if let Some(there) = cx.default_global::<Toasts>().all.get(&key).and_then(WeakEntity::upgrade) {
            return there.update(cx, |toast, cx| {
                self.focus = toast.focus.take();
                *toast = self;
                toast.wait(window, cx);
                cx.notify();
            });
        }
        let toast = cx.new(|cx| {
            self.focus = Some(cx.focus_handle());
            self.wait(window, cx);
            self
        });
        cx.default_global::<Toasts>().all.insert(key.clone(), toast.downgrade());
        // The kit stacks them, moves them and tells a screen reader that this is an alert. It would close them by a clock of
        // its own, which cannot be started later.
        let note = Notification::new().id1::<Toast>(ElementId::Name(key)).autohide(false).closable(false).p_0().rounded(theme::RADIUS);
        window.push_notification(note.content(move |_, _, _| toast.clone().into_any_element()), cx);
    }

    /// Takes away the one with this key, when what it says is no longer true.
    pub fn close(key: &SharedString, window: &mut Window, cx: &mut App) {
        let toasts = cx.default_global::<Toasts>();
        toasts.pointed = false;
        if toasts.all.remove(key).is_some() {
            window.remove_notification1::<Self>(ElementId::Name(key.clone()), cx);
        }
    }

    fn wait(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.tone != Tone::Good {
            return self.leaving = Task::ready(());
        }
        self.leaving = cx.spawn_in(window, async move |this, cx| {
            let mut left = STAYS;
            while !left.is_zero() {
                cx.background_executor().timer(STEP).await;
                let held = this.update_in(cx, |this, window, cx| {
                    let focused = this.focus.as_ref().is_some_and(|focus| focus.contains_focused(window, cx));
                    // Behind another app nobody has read it.
                    focused || cx.default_global::<Toasts>().pointed || !window.is_window_active()
                });
                match held {
                    Ok(true) => {}
                    Ok(false) => left = left.saturating_sub(STEP),
                    Err(_) => return,
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let key = this.key.clone();
                window.defer(cx, move |window, cx| Self::close(&key, window, cx));
            });
        });
    }
}

impl Render for Toast {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme, key) = (cx.theme(), self.key.clone());
        let color = self.tone.color(theme);
        let face = match self.tone {
            Tone::Bad => Icon::new(IconName::CircleX).with_size(theme::ICON).text_color(color).into_any_element(),
            Tone::Good => Icon::new(IconName::CircleCheck).with_size(theme::ICON).text_color(color).into_any_element(),
            _ => spinner(theme::ICON, color).into_any_element(),
        };
        let line = px(18.);
        // In a pile of toasts a higher one would stand out behind the others, so only a reason has more lines.
        let about = if self.tone == Tone::Bad { secret::lines("about", &self.about, 5, cx) } else { secret::line("about", &self.about, cx) };
        let said = LiveRegion::new("said", format!("{}. {}", self.title, self.about));
        let said = if self.tone == Tone::Bad { said.assertive() } else { said };
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .line_height(line)
            .child(div().font_weight(FontWeight::MEDIUM).child(self.title.clone()))
            .when(!self.about.is_empty(), |d| d.child(div().text_color(theme.muted_foreground).child(about)));
        let act = self.act.clone().map(|(verb, act)| {
            let key = key.clone();
            small(normal("act", verb)).on_click(move |_, window, cx| {
                Self::close(&key, window, cx);
                act(window, cx);
            })
        });
        let cross = Icon::new(IconName::Close).text_color(theme.muted_foreground);
        let close = icon("close", cross, "Close").size(theme::SMALL_BUTTON).mr(-theme::ROW_SIDE).on_click(move |_, window, cx| Self::close(&key, window, cx));
        h_flex()
            .id("toast")
            .when_some(self.focus.as_ref(), |d, focus| d.track_focus(focus))
            .on_hover(|on, _, cx| cx.default_global::<Toasts>().pointed = *on)
            .items_start()
            .w_full()
            .px(theme::APART)
            .py(px(14.))
            .gap(px(10.))
            .text_size(theme::BODY)
            .text_color(theme.foreground)
            .child(h_flex().flex_none().h(line).child(face))
            .child(words)
            // As high as the first line, so that one line of words stands in the middle of the toast.
            .child(h_flex().flex_none().h(line).gap(theme::TIGHT).children(act).child(close))
            .child(said.absolute().size_0().overflow_hidden())
    }
}

/// Keeps the toasts above a prompt box that they would cover. None while the page has none.
pub fn keep_clear(of: Option<Bounds<Pixels>>, window: &Window, cx: &mut App) {
    let page = window.viewport_size();
    let below = of.filter(|prompt| prompt.right() > page.width - theme::TOAST - theme::TOAST_EDGE * 2.);
    let bottom = below.map_or(theme::TOAST_EDGE, |prompt| page.height - prompt.top() + theme::CLOSE);
    if cx.theme().notification.margins.bottom != bottom {
        // Later, because the page is drawn at this moment.
        cx.defer(move |cx| {
            Theme::global_mut(cx).notification.margins.bottom = bottom;
            cx.refresh_windows();
        });
    }
}

/// A wait shorter than this shows nothing, because a shape that only flashes by is worse than none.
const MOMENT: Duration = Duration::from_millis(150);

/// The shape of what loads, once that takes longer than a moment. `id` stays the same for as long as it is one wait.
pub fn shape(id: impl Into<ElementId>, window: &mut Window, cx: &mut App, draw: impl FnOnce(&App) -> AnyElement) -> AnyElement {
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

/// One bar of such a shape, in the place of a line of text. It fades in and out quietly, and stands still when the system
/// asks for less motion.
pub fn bar(width: impl Into<DefiniteLength>, cx: &App) -> Skeleton {
    Skeleton::new().w(width.into()).h(theme::CLOSE).rounded(theme::SMALL_RADIUS).bg(cx.theme().sidebar_accent)
}

/// The same for a whole thing, such as a card.
pub fn block(height: Pixels, corners: Pixels, cx: &App) -> Skeleton {
    Skeleton::new().h(height).rounded(corners).bg(cx.theme().muted)
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    struct Page;

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            shape("shape", window, cx, |_| div().debug_selector(|| "shape".into()).size_full().into_any_element())
        }
    }

    fn window(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|_| Page);
            gpui_kit::base::Root::new(page, window, cx)
        });
        cx
    }

    #[test]
    fn each_key_of_a_shortcut_has_a_cap() {
        let mac = cfg!(target_os = "macos");
        let of = |keys| faces(&Keystroke::parse(keys).unwrap());
        assert_eq!(of(if mac { "cmd-shift-b" } else { "ctrl-shift-b" }), if mac { ["⇧", "⌘", "B"] } else { ["Ctrl", "Shift", "B"] });
        assert_eq!(of(if mac { "cmd-," } else { "ctrl-," }), if mac { ["⌘", ","] } else { ["Ctrl", ","] });
        assert_eq!(of("alt-pageup"), [if mac { "⌥" } else { "Alt" }, "Page Up"]);
        assert_eq!(of("escape"), ["Esc"]);
    }

    #[gpui_kit::test]
    fn a_toast_changes_in_place_and_leaves_only_when_it_worked(cx: &mut TestAppContext) {
        let cx = window(cx);
        let count = |cx: &mut VisualTestContext| cx.update(|window, cx| window.notifications(cx).len());
        let pass = |cx: &mut VisualTestContext, seconds| {
            for _ in 0..seconds * 10 {
                cx.executor().advance_clock(Duration::from_millis(100));
                cx.run_until_parked();
            }
        };
        cx.update(|window, cx| {
            window.activate_window();
            Toast::new("task", Tone::Busy, "Starting").show(window, cx);
            Toast::new("open", Tone::Bad, "Not opened").show(window, cx);
        });
        pass(cx, 20);
        assert_eq!(count(cx), 2, "what runs and what failed stays");
        cx.update(|window, cx| Toast::new("task", Tone::Good, "Started").show(window, cx));
        assert_eq!(count(cx), 2, "it is the same one");
        cx.update(|_, cx| cx.default_global::<Toasts>().pointed = true);
        pass(cx, 20);
        assert_eq!(count(cx), 2, "the pointer holds it");
        cx.update(|_, cx| cx.default_global::<Toasts>().pointed = false);
        pass(cx, 7);
        assert_eq!(count(cx), 1);
        cx.update(|window, cx| Toast::close(&"open".into(), window, cx));
        pass(cx, 1);
        assert_eq!(count(cx), 0);
    }

    #[gpui_kit::test]
    fn a_short_wait_shows_no_shape(cx: &mut TestAppContext) {
        let cx = window(cx);
        let seen = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("shape").is_some()
        };
        assert!(!seen(cx));
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert!(!seen(cx));
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert!(seen(cx));
    }
}
