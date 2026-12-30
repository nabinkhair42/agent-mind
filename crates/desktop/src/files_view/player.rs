use crate::changes_view::note;
use crate::theme;
use crate::ui::parts;
use agentmind_desktop::files::playable;
use agentmind_desktop::player::{self, Act, Frame, Now, jumped, time};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How far the left and the right arrow go, in seconds.
const STEP: f64 = 5.;
/// More often than most frames change. A sound only has to move its line.
const PACE: Duration = Duration::from_millis(8);
const PACE_OF_SOUND: Duration = Duration::from_millis(100);
/// A jump without playing brings one more frame, which takes the system a moment.
const SETTLED: Duration = Duration::from_secs(2);

/// It belongs to the element that shows it: once the page no longer draws that, it is gone, and with it the file, the
/// sound and the frames. So no other page has to stop it.
pub(super) struct Player {
    file: PathBuf,
    system: Result<player::Player, SharedString>,
    now: Option<Now>,
    frame: Option<Frame>,
    playing: bool,
    muted: bool,
    line: Entity<SliderState>,
    /// While the person moves the line, it does not follow the file.
    held: bool,
    acted: Instant,
    /// None while nothing can change.
    watching: Option<Task<()>>,
    _moved: Subscription,
}

impl Player {
    pub(super) fn new(file: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let line = cx.new(|_| SliderState::new().step(0.));
        let _moved = cx.subscribe_in(&line, window, |this, _, event: &SliderEvent, window, cx| match event {
            SliderEvent::Change(_) => {
                this.held = true;
                cx.notify();
            }
            SliderEvent::Release(to) => {
                this.held = false;
                this.jump(f64::from(to.end()), window, cx);
            }
        });
        #[cfg(not(target_os = "macos"))]
        cx.on_release(|this, cx| {
            if let Some(frame) = this.frame.take() {
                cx.drop_image(frame, None);
            }
        })
        .detach();
        let system = player::Player::open(&file).map_err(SharedString::from);
        let mut this = Self {
            file,
            system,
            now: None,
            frame: None,
            playing: false,
            muted: false,
            line,
            held: false,
            acted: Instant::now(),
            watching: None,
            _moved,
        };
        this.watch(window, cx);
        this
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(system) = &self.system {
            system.act(act);
        }
        self.acted = Instant::now();
        self.watch(window, cx);
        cx.notify();
    }

    pub(super) fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = &self.now else { return };
        if !self.playing && now.ended {
            self.jump(0., window, cx);
        }
        self.playing ^= true;
        self.act(if self.playing { Act::Play } else { Act::Pause }, window, cx);
    }

    fn jump(&mut self, to: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = &mut self.now else { return };
        (now.at, now.ended) = (jumped(to, 0., now.whole), false);
        let to = now.at;
        self.line.update(cx, |line, cx| line.set_value(to as f32, window, cx));
        self.act(Act::Jump(to), window, cx);
    }

    /// The arrows, wherever in the player the keyboard is.
    pub(super) fn arrow(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let by = match event.keystroke.key.as_str() {
            _ if event.keystroke.modifiers.modified() => return,
            "left" => -STEP,
            "right" => STEP,
            _ => return,
        };
        let Some(now) = &self.now else { return };
        self.jump(jumped(now.at, by, now.whole), window, cx);
        cx.stop_propagation();
    }

    /// Where no button has the keyboard, which would be pressed with it.
    pub(super) fn space(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" && !event.keystroke.modifiers.modified() {
            self.toggle(window, cx);
            cx.stop_propagation();
        }
    }

    fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.watching.is_some() {
            return;
        }
        self.watching = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(Some(pace)) = this.update_in(cx, |this, window, cx| this.look(window, cx)) {
                cx.background_executor().timer(pace).await;
            }
        }));
    }

    /// When to look again. None once nothing can change by itself.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Duration> {
        let looked = self.system.as_ref().map_err(SharedString::clone).and_then(|system| Ok(system.look()?));
        let pace = match looked {
            Err(why) => {
                self.system = Err(why);
                self.playing = false;
                cx.notify();
                None
            }
            Ok(None) => Some(PACE),
            Ok(Some(mut now)) => {
                let (frame, at) = (now.frame.take(), now.at);
                let moved = self.now.as_ref().is_none_or(|before| before.at != at || before.ended != now.ended);
                let pace = if now.size.is_some() { PACE } else { PACE_OF_SOUND };
                if self.now.as_ref().is_none_or(|before| before.whole != now.whole) {
                    self.line.update(cx, |line, cx| line.set_max(now.whole.max(0.1) as f32, window, cx));
                }
                if moved && !self.held {
                    self.line.update(cx, |line, cx| line.set_value(at as f32, window, cx));
                }
                if self.playing && now.ended {
                    self.playing = false;
                    self.act(Act::Pause, window, cx);
                }
                // A video is drawn anew with its frames and not in between.
                if frame.is_some() || moved && (now.size.is_none() || now.ended) || self.now.is_none() {
                    cx.notify();
                }
                if let Some(_before) = frame.and_then(|frame| self.frame.replace(frame)) {
                    #[cfg(not(target_os = "macos"))]
                    cx.drop_image(_before, None);
                }
                self.now = Some(now);
                (self.playing || self.acted.elapsed() < SETTLED).then_some(pace)
            }
        };
        if pace.is_none() {
            self.watching = None;
        }
        pace
    }

    fn cannot(&self, why: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let open = parts::normal("usual", "Open in your usual app").on_click(cx.listener(|this, _, window, cx| {
            let file = this.file.clone();
            cx.spawn_in(window, async move |_, cx| {
                // It may have become a link to something else since.
                if let Some(file) = cx.background_spawn(async move { playable(&file) }).await {
                    let _ = cx.update(|_, cx| cx.open_with_system(&file));
                }
            })
            .detach();
        }));
        note(None, why, cx).child(open.mt(theme::CLOSE)).into_any_element()
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Err(why) = &self.system {
            return self.cannot(why.clone(), cx);
        }
        let Some(now) = &self.now else {
            return parts::shape("opening", window, cx, |cx| {
                let bar = parts::bar(relative(1.), cx);
                h_flex()
                    .id("opening-file")
                    .role(Role::Status)
                    .aria_label("Opening the file")
                    .size_full()
                    .p(theme::APART)
                    .child(bar)
                    .into_any_element()
            });
        };
        let whole = time(now.whole);
        let at = time(if self.held { f64::from(self.line.read(cx).value().end()) } else { now.at });
        let (icon, says) =
            if self.playing { (assets::IconName::Pause, "Pause") } else { (assets::IconName::Play, "Play") };
        let play = parts::icon("play", icon, says).on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx)));
        let (icon, says) =
            if self.muted { (assets::IconName::VolumeX, "Unmute") } else { (assets::IconName::Volume2, "Mute") };
        let mute = parts::icon("mute", icon, says).on_click(cx.listener(|this, _, window, cx| {
            this.muted ^= true;
            this.act(Act::Mute(this.muted), window, cx);
        }));
        let line = Slider::new(&self.line).accessibility_label(format!("Position, {at} of {whole}"));
        // As wide as the whole time from the start, so that the line keeps its length.
        let at = div()
            .relative()
            .child(div().invisible().child(whole.clone()))
            .child(div().absolute().inset_0().text_right().child(at));
        let controls = h_flex()
            .flex_none()
            .w_full()
            .gap(theme::CLOSE)
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .font_features(theme::numbers())
            .child(play)
            .child(at)
            .child(div().flex_1().min_w_0().on_key_down(cx.listener(Self::space)).child(line))
            .child(whole)
            .child(mute);
        let picture = now.size.map(|(width, height)| {
            div()
                .id("video")
                .role(Role::Image)
                .aria_label("Video")
                .w_full()
                .max_w(px(width))
                .min_h_0()
                .aspect_ratio(width / height)
                .children(self.frame.clone().map(drawn))
        });
        v_flex()
            .id("player")
            .role(Role::Group)
            .aria_label("Player")
            .capture_key_down(cx.listener(Self::arrow))
            .size_full()
            .p(theme::APART)
            .gap(theme::CLOSE)
            .items_center()
            .justify_center()
            .children(picture)
            .child(controls)
            .into_any_element()
    }
}

#[cfg(target_os = "macos")]
fn drawn(frame: Frame) -> impl IntoElement {
    surface(frame).size_full()
}

#[cfg(not(target_os = "macos"))]
fn drawn(frame: Frame) -> impl IntoElement {
    img(frame).size_full().object_fit(ObjectFit::Contain)
}
