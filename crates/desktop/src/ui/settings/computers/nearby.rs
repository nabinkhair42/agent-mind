//! Connecting to a computer on the same network: look for it, then compare six digits on both.

use super::super::super::Shared;
use super::super::{Note, line, quiet_button, row, say};
use super::{computer, drawing};
use crate::theme;
use agentmind_desktop::app::{Found, HERE, Looking, Nearby, Over, Step};
use agentmind_desktop::settings::{digits, outcome, over, searching, sharing};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(500);
/// Until "They match" can be pressed, so that a double click on Compare does not confirm.
const READ_FIRST: Duration = Duration::from_secs(2);
/// The digits are read from one screen to the other, so they are larger than any other text.
const DIGITS: Pixels = px(32.);
const TITLE: &str = "Computers on this network";
const QUESTION: &str = "Do both computers show the same number?";

enum Look {
    Off,
    Starting { _task: Task<()> },
    /// Dropping `looking` ends it, and hides this computer.
    On { looking: Looking, since: Instant, _ticking: Task<()> },
}

pub struct Finder {
    shared: Shared,
    /// The name of this computer as everyone on the network will see it. None until it was read.
    name: Option<Result<String, String>>,
    look: Look,
    /// Why looking did not begin.
    failed: Option<String>,
    now: Nearby,
    /// The digits on both screens, and since when. They stay until both confirmed, because the other person reads them here.
    digits: Option<(String, Instant)>,
    /// Around everything here.
    focus: FocusHandle,
    /// Around the digits. Not one of the buttons, so that Enter confirms nothing.
    comparing: FocusHandle,
    /// The button to look or to stop, which gets the focus when the others go away.
    button: FocusHandle,
}

impl Finder {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        let (focus, comparing, button) = (cx.focus_handle(), cx.focus_handle(), cx.focus_handle());
        Self { shared, name: None, look: Look::Off, failed: None, now: Nearby::default(), digits: None, focus, comparing, button }
    }

    pub fn read_name(&mut self, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        cx.spawn(async move |this, cx| {
            let name = cx.background_spawn(async move { backend.nearby_name() }).await;
            let _ = this.update(cx, |this, cx| {
                this.name = Some(name);
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether anything is going on, or is still told.
    pub fn is_open(&self) -> bool {
        !matches!(self.look, Look::Off)
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        self.stop(cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let looking = cx.background_spawn(async move { backend.look_nearby() }).await;
            let _ = this.update_in(cx, |this, window, cx| match looking {
                Ok(looking) => this.follow(looking, window, cx),
                Err(why) => {
                    this.stop(cx);
                    this.failed = Some(why);
                }
            });
        });
        self.look = Look::Starting { _task: task };
        // A click with the mouse gives no focus. With it, the comparison gets the focus when it appears.
        self.button.focus(window, cx);
    }

    fn follow(&mut self, looking: Looking, window: &mut Window, cx: &mut Context<Self>) {
        let ticking = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update_in(cx, |this, window, cx| this.read(window, cx)).is_err() {
                    return;
                }
            }
        });
        self.look = Look::On { looking, since: Instant::now(), _ticking: ticking };
        self.read(window, cx);
    }

    /// Hides this computer, and ends an attempt that not both have confirmed.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        (self.look, self.failed, self.now, self.digits) = (Look::Off, None, Nearby::default(), None);
        cx.notify();
    }

    /// Takes over how far it is. It is in memory, so this costs nothing.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Look::On { looking, .. } = &self.look else { return };
        let was = busy(&self.now.step);
        self.now = looking.now();
        match &self.now.step {
            Step::Comparing { digits, .. } if self.digits.as_ref().is_none_or(|(old, _)| old != digits) => self.digits = Some((digits.clone(), Instant::now())),
            Step::Comparing { .. } | Step::Confirmed => {}
            _ => self.digits = None,
        }
        // The button that had the focus goes away. Someone who writes elsewhere on the page stays there.
        if busy(&self.now.step) != was && self.focus.contains_focused(window, cx) {
            if was { &self.button } else { &self.comparing }.focus(window, cx);
        }
        cx.notify();
    }

    fn act(&mut self, act: impl FnOnce(&Looking), window: &mut Window, cx: &mut Context<Self>) {
        if let Look::On { looking, .. } = &self.look {
            act(looking);
        }
        self.read(window, cx);
    }

    fn can_confirm(&self) -> bool {
        matches!(self.now.step, Step::Comparing { .. }) && self.digits.as_ref().is_some_and(|(_, since)| since.elapsed() >= READ_FIRST)
    }

    fn answer(&mut self, same: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !same || self.can_confirm() {
            self.act(|looking| looking.answer(same), window, cx);
            if busy(&self.now.step) {
                self.comparing.focus(window, cx);
            }
        }
    }

    fn cancel(&self, id: impl Into<ElementId>, cx: &mut Context<Self>) -> Button {
        quiet_button(id, "Cancel", cx).accessibility_label("Cancel connecting").on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            // It stands where Connect was, so a double click there would end at once what it began.
            if event.click_count() < 2 {
                this.act(Looking::cancel, window, cx);
            }
        }))
    }

    /// Before looking, and once it has ended.
    fn before(&self, note: Note, cx: &mut Context<Self>) -> AnyElement {
        let starting = matches!(self.look, Look::Starting { .. });
        let button = Button::new("look")
            .track_focus(&self.button)
            .primary()
            .label("Look for computers")
            .loading(starting)
            .disabled(!matches!(self.name, Some(Ok(_))))
            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)));
        // Connecting is what the page is for while there is no team. Once looking has ended, what it says matters more.
        if self.now.over.is_some() || self.shared.backend.computers().iter().any(|computer| computer.id != HERE) {
            return row("nearby-note", TITLE, note, button, cx).into_any_element();
        }
        let title = div().font_weight(FontWeight::MEDIUM).child(TITLE);
        let text = v_flex().items_center().gap(px(2.)).text_center().child(title).child(say("nearby-note", note, cx));
        v_flex().items_center().py(theme::WIDE).gap(theme::NEAR).child(drawing(cx)).child(text).child(button).into_any_element()
    }

    fn list(&self, since: Instant, cx: &mut Context<Self>) -> AnyElement {
        let found = &self.now.found;
        let note = outcome(&self.now.step).unwrap_or_else(|| Ok(searching(!found.is_empty(), since.elapsed(), self.now.blocked).into()));
        let note = note.map(SharedString::from).map_err(SharedString::from);
        let top = match &self.now.over {
            Some(why) => {
                let ended = over(why).map(SharedString::from).map_err(SharedString::from);
                // How the last attempt ended can say what the person must do now, so it stays beside this.
                match outcome(&self.now.step) {
                    None => self.before(ended, cx),
                    Some(_) => v_flex().child(say("nearby-ended", note, cx).pt(theme::NEAR)).child(self.before(ended, cx)).into_any_element(),
                }
            }
            None => {
                let quiet = cx.theme().muted_foreground;
                let looking = h_flex().gap(theme::CLOSE).text_color(quiet).child(Spinner::new().icon(IconName::LoaderCircle).with_size(theme::SMALL_ICON).color(quiet)).child("Looking");
                let stop = quiet_button("look", "Stop", cx).track_focus(&self.button).accessibility_label("Stop looking for computers").on_click(cx.listener(|this, _, window, cx| {
                    this.stop(cx);
                    this.button.focus(window, cx);
                }));
                row("nearby-note", TITLE, note, h_flex().gap(theme::NEAR).child(looking).child(stop), cx).into_any_element()
            }
        };
        let calling = match &self.now.step {
            Step::Calling(id) => Some(id.as_str()),
            _ => None,
        };
        let shown = self.now.over.is_none() || calling.is_some();
        let mut rows: Vec<AnyElement> = found.iter().filter(|_| shown).map(|one| self.found(one, calling, cx).into_any_element()).collect();
        // It left the list, but may still answer.
        if calling.is_some_and(|id| !found.iter().any(|one| one.id == id)) {
            let cancel = self.cancel("cancel-call", cx);
            rows.push(row("calling", "The other computer", Ok("Press Compare on that computer.".into()), cancel, cx).into_any_element());
        }
        if self.now.full && shown {
            let full = say("nearby-full", Ok("The list is full. If the computer is missing, use an invite.".into()), cx);
            rows.push(full.py(theme::NEAR).into_any_element());
        }
        // The lines between them reach the edges of the surface, as between the other rows.
        let border = cx.theme().sidebar_accent;
        let rows = rows.into_iter().map(|row| div().mx(-theme::NEAR).px(theme::NEAR).border_t_1().border_color(border).child(row));
        v_flex().child(top).children(rows).into_any_element()
    }

    /// One computer that looks too. Its name comes from there, and nothing has proved it.
    fn found(&self, one: &Found, calling: Option<&str>, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = one.id.clone();
        let called = calling == Some(&one.id);
        // The same id for each, so that the focus stays.
        let button = if called {
            self.cancel("act", cx)
        } else if one.calls {
            let button = Button::new("act").primary().label("Compare").accessibility_label(format!("Compare with {}", one.name));
            button.on_click(cx.listener(move |this, _, window, cx| this.act(|looking| looking.compare(&id), window, cx)))
        } else {
            let button = quiet_button("act", "Connect", cx).accessibility_label(format!("Connect {}", one.name));
            button.on_click(cx.listener(move |this, _, window, cx| this.act(|looking| looking.connect(&id), window, cx)))
        };
        let button = button.disabled(calling.is_some() && !called);
        let state = if called { Some("Press Compare on that computer.") } else { one.calls.then_some("Wants to connect.") };
        let twice = one.same_name.then_some("Your team already has a computer with this name.");
        let note: Vec<&str> = state.into_iter().chain(twice).collect();
        let name = div().truncate().child(format!("\"{}\"", one.name));
        let note = (!note.is_empty()).then(|| say("act-note", Ok(note.join(" ").into()), cx));
        computer(line(name, div().children(note), button), assets::IconName::Monitor, true, cx).id(SharedString::from(one.id.clone()))
    }

    /// Nothing in here was written by the other side, because it could carry the digits that the person expects.
    fn compare(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (drawn, read) = self.digits.as_ref().map(|(all, _)| digits(all)).unwrap_or_default();
        let number = div()
            .id("digits")
            .test_support()
            .role(Role::Alert)
            .aria_label(read.clone())
            .font_family(theme.mono_font_family.clone())
            .font_weight(FontWeight::MEDIUM)
            .text_size(DIGITS)
            .line_height(relative(1.25))
            .child(drawn);
        let (text, buttons) = match &self.now.step {
            Step::Comparing { here, there, removed, .. } => {
                // Neither is blue: whoever has not compared should not be led to one of them.
                let yes = quiet_button("match", "They match", cx).disabled(!self.can_confirm()).on_click(cx.listener(|this, _, window, cx| this.answer(true, window, cx)));
                let no = quiet_button("differ", "They don't match", cx).on_click(cx.listener(|this, _, window, cx| this.answer(false, window, cx)));
                (sharing(*here, *there, *removed), h_flex().gap(theme::CLOSE).child(yes).child(no))
            }
            step => {
                let text = outcome(step).and_then(Result::ok).unwrap_or_default();
                (text, h_flex().when(*step == Step::Confirmed, |d| d.child(self.cancel("cancel-match", cx))))
            }
        };
        let connecting = self.now.step == Step::Connecting;
        let wait = connecting.then(|| Spinner::new().icon(IconName::LoaderCircle).with_size(theme::ICON).color(cx.theme().muted_foreground));
        let title = (!connecting).then(|| div().font_weight(FontWeight::MEDIUM).child(QUESTION));
        let label = if connecting { "Connecting".into() } else { format!("{QUESTION} {read}") };
        v_flex()
            .id("comparing")
            .test_support()
            .track_focus(&self.comparing)
            .role(Role::Group)
            .aria_label(label)
            .items_center()
            .py(theme::WIDE)
            .gap(theme::NEAR)
            .children(title)
            .when(!connecting, |d| d.child(number))
            .children(wait)
            .child(say("sharing", Ok(text.into()), cx).max_w(theme::DIALOG_WIDTH).text_center())
            .child(buttons)
            .into_any_element()
    }
}

/// From the digits until both are in one team, which takes the place of the list.
fn busy(step: &Step) -> bool {
    matches!(step, Step::Comparing { .. } | Step::Confirmed | Step::Connecting)
}

impl Render for Finder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = match &self.look {
            Look::On { .. } if busy(&self.now.step) => self.compare(cx),
            Look::On { since, .. } => self.list(*since, cx),
            Look::Off | Look::Starting { .. } => {
                let note = match (&self.failed, &self.name) {
                    (Some(why), _) => over(&Over::Broken(why.clone())).map(SharedString::from).map_err(SharedString::from),
                    (None, None) => Ok("Reading the name of this computer.".into()),
                    (None, Some(Ok(name))) => Ok(format!("Everyone on this network will see the name \"{name}\" for ten minutes.").into()),
                    (None, Some(Err(why))) => Err(format!("The name of this computer cannot be read. {why}").into()),
                };
                self.before(note, cx)
            }
        };
        div().track_focus(&self.focus).child(view)
    }
}
