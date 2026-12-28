use super::{Tone, icon, normal, small, spinner};
use crate::theme;
use crate::ui::{StopEditing, secret};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, Theme, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// How long a toast stays that says that something worked.
const STAYS: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(250);

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A short message at the bottom right, for a result that the page does not show. Showing one with the same key changes the
/// one that is there. It goes away by itself only when it says that something worked, and never under the pointer or the
/// keyboard.
pub struct Toast {
    key: SharedString,
    /// Calm is a hint, which also goes away by itself.
    tone: Tone,
    title: SharedString,
    about: SharedString,
    act: Option<(&'static str, Act)>,
    focus: Option<FocusHandle>,
    leaving: Task<()>,
}

#[derive(Default)]
pub(super) struct Toasts {
    all: HashMap<SharedString, WeakEntity<Toast>>,
    /// The key of the one under the pointer. It holds all of them.
    pub(super) pointed: Option<SharedString>,
}

impl Global for Toasts {}

impl Toasts {
    /// One that went away with its window no longer has the pointer.
    fn held(&self) -> bool {
        self.pointed.as_ref().and_then(|key| self.all.get(key)).is_some_and(|toast| toast.upgrade().is_some())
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
            leaving: Task::ready(()),
        }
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
        let note = Notification::new()
            .id1::<Toast>(ElementId::Name(key))
            .autohide(false)
            .closable(false)
            .p_0()
            .rounded(theme::RADIUS);
        window.push_notification(note.content(move |_, _, _| toast.clone().into_any_element()), cx);
    }

    /// Takes away the one with this key, when what it says is no longer true.
    pub fn close(key: &SharedString, window: &mut Window, cx: &mut App) {
        let toasts = cx.default_global::<Toasts>();
        toasts.pointed.take_if(|pointed| pointed == key);
        if toasts.all.remove(key).is_some() {
            window.remove_notification1::<Self>(ElementId::Name(key.clone()), cx);
        }
    }

    fn wait(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !matches!(self.tone, Tone::Good | Tone::Calm) {
            return self.leaving = Task::ready(());
        }
        self.leaving = cx.spawn_in(window, async move |this, cx| {
            let mut left = STAYS;
            while !left.is_zero() {
                cx.background_executor().timer(STEP).await;
                let held = this.update_in(cx, |this, window, cx| {
                    let focused = this.focus.as_ref().is_some_and(|focus| focus.contains_focused(window, cx));
                    // Behind another app nobody has read it.
                    focused || cx.default_global::<Toasts>().held() || !window.is_window_active()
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
            Tone::You | Tone::Calm => {
                Icon::new(IconName::Info).with_size(theme::ICON).text_color(color).into_any_element()
            }
            Tone::Busy => spinner(theme::ICON, color).into_any_element(),
        };
        let line = px(18.);
        // In a pile of toasts a higher one would stand out behind the others, so only a reason has more lines.
        let about = if self.tone == Tone::Bad {
            secret::lines("about", &self.about, 5, cx)
        } else {
            secret::line("about", &self.about, cx)
        };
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
        let close = icon("close", cross, "Close")
            .size(theme::SMALL_BUTTON)
            .mr(-theme::ROW_SIDE)
            .on_click(move |_, window, cx| Self::close(&key, window, cx));
        h_flex()
            .id("toast")
            .when_some(self.focus.as_ref(), |d, focus| d.track_focus(focus))
            // Escape closes it, and the page has the keyboard again.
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
