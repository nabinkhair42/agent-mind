use super::{Tone, icon, normal, small, spinner};
use crate::theme;
use crate::ui::{StopEditing, secret};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

const STAYS: Duration = Duration::from_secs(5);
/// With a button, which takes longer to read and to reach.
const STAYS_TO_ACT: Duration = Duration::from_secs(10);
const STEP: Duration = Duration::from_millis(250);
/// While the line of the time left moves. Each step draws the window, so there are no more than it needs.
const LINE_STEP: Duration = Duration::from_millis(50);

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A short message at the bottom right, for a result that the page does not show. Showing one with the same key changes
/// the one that is there. It goes away by itself only when it says that something worked, and never under the pointer
/// or the keyboard.
pub struct Toast {
    key: SharedString,
    /// Calm is a hint, which also goes away by itself.
    tone: Tone,
    title: SharedString,
    about: SharedString,
    act: Option<(&'static str, Act)>,
    focus: Option<FocusHandle>,
    /// Zero for one that stays until it is closed.
    left: Duration,
    leaving: Task<()>,
}

#[derive(Default)]
pub(super) struct Toasts {
    pub(super) all: HashMap<SharedString, WeakEntity<Toast>>,
    /// The key of the one under the pointer. It holds all of them.
    pub(super) pointed: Option<SharedString>,
    /// In the order in which they came, as the kit piles them.
    order: Vec<(WindowId, SharedString)>,
}

impl Global for Toasts {}

impl Toasts {
    /// One that went away with its window no longer has the pointer.
    fn held(&self) -> bool {
        self.pointed.as_ref().and_then(|key| self.all.get(key)).is_some_and(|toast| toast.upgrade().is_some())
    }

    fn front(&self, window: WindowId) -> Option<&SharedString> {
        let alive = |key: &SharedString| self.all.get(key).is_some_and(|toast| toast.upgrade().is_some());
        self.order.iter().rfind(|(at, key)| *at == window && alive(key)).map(|(_, key)| key)
    }
}

impl Toast {
    pub fn new(key: impl Into<SharedString>, tone: Tone, title: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            tone,
            title: title.into(),
            about: SharedString::default(),
            act: None,
            focus: None,
            left: Duration::ZERO,
            leaving: Task::ready(()),
        }
    }

    pub fn about(mut self, words: impl Into<SharedString>) -> Self {
        self.about = words.into();
        self
    }

    /// It also closes the toast.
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
        let toasts = cx.default_global::<Toasts>();
        toasts.all.insert(key.clone(), toast.downgrade());
        toasts.order.push((window.window_handle().window_id(), key.clone()));
        // The kit stacks them, moves them and tells a screen reader that this is an alert. It would close them by a
        // clock of its own, which cannot be started later.
        let note = Notification::new()
            .id1::<Toast>(ElementId::Name(key))
            .autohide(false)
            .closable(false)
            .p_0()
            .rounded(theme::RADIUS);
        window.push_notification(note.content(move |_, _, _| toast.clone().into_any_element()), cx);
    }

    pub fn close(key: &SharedString, window: &mut Window, cx: &mut App) {
        let toasts = cx.default_global::<Toasts>();
        toasts.pointed.take_if(|pointed| pointed == key);
        toasts.order.retain(|(_, one)| one != key);
        if toasts.all.remove(key).is_some() {
            window.remove_notification1::<Self>(ElementId::Name(key.clone()), cx);
        }
    }

    fn wait(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !matches!(self.tone, Tone::Good | Tone::Calm) {
            return self.leaving = Task::ready(());
        }
        self.left = if self.act.is_some() { STAYS_TO_ACT } else { STAYS };
        let line = self.time_left(cx).is_some();
        let step = if line { LINE_STEP } else { STEP };
        self.leaving = cx.spawn_in(window, async move |this, cx| {
            let (mut held, mut gone) = (false, false);
            while !gone {
                cx.background_executor().timer(if held { STEP } else { step }).await;
                let now = this.update_in(cx, |this, window, cx| {
                    let focused = this.focus.as_ref().is_some_and(|focus| focus.contains_focused(window, cx));
                    // Behind another app nobody has read it.
                    let held = focused || cx.default_global::<Toasts>().held() || !window.is_window_active();
                    if !held {
                        this.left = this.left.saturating_sub(step);
                        if line {
                            cx.notify();
                        }
                    }
                    (held, this.left.is_zero())
                });
                let Ok(now) = now else { return };
                (held, gone) = now;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let key = this.key.clone();
                window.defer(cx, move |window, cx| Self::close(&key, window, cx));
            });
        });
    }

    /// From 1 down to 0. None where no line shows it.
    pub(super) fn time_left(&self, cx: &App) -> Option<f32> {
        let shows = self.act.is_none() && !self.left.is_zero() && !cx.reduce_motion();
        shows.then(|| self.left.div_duration_f32(STAYS))
    }
}

impl Toast {
    /// The kit puts the bottom of one that is behind just above that of the next, so a higher one would show its words
    /// and its button above that. Until the pointer or the keyboard opens the pile it shows only its title.
    pub(super) fn behind(&self, window: &Window, cx: &App) -> bool {
        let Some(toasts) = cx.try_global::<Toasts>() else { return false };
        let focused = |toast: &WeakEntity<Toast>| {
            let focus = toast.upgrade().and_then(|toast| toast.read(cx).focus.clone());
            focus.is_some_and(|focus| focus.contains_focused(window, cx))
        };
        let open = toasts.held()
            || self.focus.as_ref().is_some_and(|focus| focus.contains_focused(window, cx))
            || toasts.all.iter().any(|(key, toast)| *key != self.key && focused(toast));
        !open && toasts.front(window.window_handle().window_id()).is_some_and(|front| *front != self.key)
    }
}

impl Render for Toast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let behind = self.behind(window, cx);
        let (theme, key) = (cx.theme(), self.key.clone());
        let color = self.tone.color(theme);
        let mark = |name| Icon::new(name).with_size(theme::ICON).text_color(color).into_any_element();
        let face = match self.tone {
            Tone::Bad => mark(IconName::CircleX),
            Tone::Good => mark(IconName::CircleCheck),
            Tone::You | Tone::Calm => mark(IconName::Info),
            Tone::Busy => spinner(theme::ICON, color).into_any_element(),
        };
        let line = px(18.);
        // Only a reason needs more lines than one.
        let about = if self.tone == Tone::Bad {
            secret::lines("about", &self.about, 5, cx)
        } else {
            secret::line("about", &self.about, cx)
        };
        let said = LiveRegion::new("said", format!("{}. {}", self.title, self.about));
        let said = if self.tone == Tone::Bad { said.assertive() } else { said };
        let act = self.act.clone().filter(|_| !behind).map(|(verb, act)| {
            let key = key.clone();
            let button = small(normal("act", verb)).self_start().mt(theme::CLOSE);
            button.on_click(move |_, window, cx| {
                Self::close(&key, window, cx);
                act(window, cx);
            })
        });
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .line_height(line)
            .child(div().font_weight(FontWeight::MEDIUM).when(behind, |d| d.truncate()).child(self.title.clone()))
            .when(!self.about.is_empty() && !behind, |d| d.child(div().text_color(theme.muted_foreground).child(about)))
            .children(act);
        let line_left = self.time_left(cx).map(|left| {
            // Round corners do not cut what is in them. So this is the lowest strip of a surface that is as wide as the
            // toast and has its corners, inside the border of 1 px that the kit draws.
            let surface = div().absolute().bottom_0().left_0().w(relative(1. / left)).h(theme::RADIUS * 2.);
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w(relative(left))
                .h(theme::TIME_LEFT)
                .overflow_hidden()
                .child(surface.rounded(theme::RADIUS - px(1.)).bg(theme.link))
        });
        let cross = Icon::new(IconName::Close).text_color(theme.muted_foreground);
        let close = icon("close", cross, "Close")
            .size(theme::SMALL_BUTTON)
            .mr(-theme::ROW_SIDE)
            .on_click(move |_, window, cx| Self::close(&key, window, cx));
        h_flex()
            .id("toast")
            .test_support()
            .when_some(self.focus.as_ref(), |d, focus| d.track_focus(focus))
            .key_context("Editing")
            .on_action(cx.listener(|this, _: &StopEditing, window, cx| Self::close(&this.key, window, cx)))
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                let key = Some(this.key.clone());
                let toasts = cx.default_global::<Toasts>();
                if *on {
                    toasts.pointed = key;
                } else if toasts.pointed == key {
                    toasts.pointed = None;
                }
            }))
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
            .child(h_flex().flex_none().h(line).child(close))
            .children(line_left)
            .child(said.absolute().size_0().overflow_hidden())
    }
}

/// What the toasts would cover: the status bar, the prompt box, and a card over an open file.
#[derive(Default)]
struct Clear {
    /// The windows that show the status bar. The kit has one place for the toasts of all windows, and a flag that two
    /// windows set differently would draw both again and again.
    bar: HashSet<WindowId>,
    prompt: Option<Bounds<Pixels>>,
    card: Option<Bounds<Pixels>>,
    /// This frame drew the card.
    drawn: bool,
}

impl Global for Clear {}

/// `of` is the prompt box, which the toasts would cover. None while the page has none.
pub fn keep_clear(of: Option<Bounds<Pixels>>, window: &Window, cx: &mut App) {
    cx.default_global::<Clear>().prompt = of;
    lift(window, cx);
}

/// The status bar is shown along the bottom of the window.
pub fn keep_clear_of_bar(shown: bool, window: &Window, cx: &mut App) {
    let open: HashSet<_> = cx.windows().iter().map(AnyWindowHandle::window_id).collect();
    let (clear, id) = (cx.default_global::<Clear>(), window.window_handle().window_id());
    let before = clear.bar.clone();
    clear.bar.retain(|id| open.contains(id));
    if shown {
        clear.bar.insert(id);
    } else {
        clear.bar.remove(&id);
    }
    if clear.bar != before {
        lift(window, cx);
    }
}

/// `of` is a card that floats over an open file. None once it is gone.
pub fn keep_clear_of_card(of: Option<Bounds<Pixels>>, window: &Window, cx: &mut App) {
    let clear = cx.default_global::<Clear>();
    clear.drawn = of.is_some();
    if clear.card != of {
        clear.card = of;
        lift(window, cx);
    }
}

/// Before each frame of the window. A card that the frame does not draw went with its page, as when another tab is
/// chosen, and then nothing else says that it is gone.
pub fn forget_card_unless_drawn(window: &Window, cx: &mut App) {
    cx.default_global::<Clear>().drawn = false;
    // After the frame is drawn.
    window.defer(cx, |window, cx| {
        if !cx.global::<Clear>().drawn {
            keep_clear_of_card(None, window, cx);
        }
    });
}

fn lift(window: &Window, cx: &mut App) {
    let page = window.viewport_size();
    let clear = cx.global::<Clear>();
    let below = [clear.prompt, clear.card].into_iter().flatten();
    let below = below.filter(|part| part.right() > page.width - theme::TOAST - theme::TOAST_EDGE * 2.);
    let edge = if !clear.bar.is_empty() { theme::STATUS_BAR + theme::TOAST_EDGE } else { theme::TOAST_EDGE };
    let bottom = below.map(|part| page.height - part.top() + theme::CLOSE).fold(edge, Pixels::max);
    if cx.theme().notification.margins.bottom != bottom {
        // Later, because the page is drawn at this moment.
        cx.defer(move |cx| {
            Theme::global_mut(cx).notification.margins.bottom = bottom;
            cx.refresh_windows();
        });
    }
}
