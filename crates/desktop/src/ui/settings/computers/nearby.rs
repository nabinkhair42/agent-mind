//! Connecting to a computer on the same network: press Connect, and type the code that the other computer shows.

use super::super::super::Shared;
use super::super::super::parts::{self, Tone};
use super::super::{Note, line, quiet_button, row, say};
use super::{computer, drawing};
use crate::theme;
use agentmind_desktop::app::{Found, HERE, Looking, Nearby, Over, Step};
use agentmind_desktop::settings::{Search, digits, outcome, over, searching, sharing};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{OtpEvent, OtpInput, OtpState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::*;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(500);
/// The code is read from one screen to the other, so it is larger than any other text.
const DIGITS: Pixels = px(32.);
const CALLING: &str = "Waiting for that device.";
const TITLE: &str = "Devices on this network";

enum Look {
    Off,
    Starting {
        _task: Task<()>,
    },
    /// Dropping `looking` ends it, and hides this computer.
    On {
        looking: Looking,
        since: Instant,
        _ticking: Task<()>,
    },
}

pub struct Finder {
    shared: Shared,
    /// The name of this computer as everyone on the network will see it. None until it was read.
    name: Option<Result<String, String>>,
    look: Look,
    /// Why looking did not begin.
    failed: Option<String>,
    now: Nearby,
    /// Where the code of the other computer is typed.
    code: Entity<OtpState>,
    /// Around everything here.
    focus: FocusHandle,
    /// Around the code that this computer shows.
    showing: FocusHandle,
    /// The button to look or to stop, which gets the focus when the others go away.
    button: FocusHandle,
    _typed: Subscription,
}

impl Finder {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let showing = cx.focus_handle();
        let button = cx.focus_handle();
        let code = cx.new(|cx| OtpState::new(6, window, cx));
        let typed = cx.subscribe_in(&code, window, |this, code, event: &OtpEvent, window, cx| {
            if matches!(event, OtpEvent::Complete) {
                let code = code.read(cx).value().clone();
                this.act(|looking| looking.code(&code), window, cx);
            }
        });
        Self {
            shared,
            name: None,
            look: Look::Off,
            failed: None,
            now: Nearby::default(),
            code,
            focus,
            showing,
            button,
            _typed: typed,
        }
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
        // A click with the mouse gives no focus. With it, the field for the code gets the focus when it appears.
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

    /// Hides this computer, and ends an attempt before the code was right.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.look = Look::Off;
        self.failed = None;
        self.now = Nearby::default();
        cx.notify();
    }

    /// Takes over how far it is. It is in memory, so this costs nothing.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Look::On { looking, .. } = &self.look else { return };
        let was = std::mem::replace(&mut self.now, looking.now()).step;
        let (is, before) = (place(&self.now.step), place(&was));
        if is != before {
            // For another computer, or after a wrong code.
            self.code.update(cx, |code, cx| code.set_value("", window, cx));
            // What had the focus goes away. Someone who writes elsewhere on the page stays there.
            if self.focus.contains_focused(window, cx) {
                match is {
                    Place::List => self.button.focus(window, cx),
                    Place::Field(_) => self.code.focus_handle(cx).focus(window, cx),
                    Place::Code => self.showing.focus(window, cx),
                }
            }
        }
        cx.notify();
    }

    fn act(&mut self, act: impl FnOnce(&Looking), window: &mut Window, cx: &mut Context<Self>) {
        if let Look::On { looking, .. } = &self.look {
            act(looking);
        }
        self.read(window, cx);
    }

    fn cancel(&self, id: impl Into<ElementId>, cx: &mut Context<Self>) -> Button {
        quiet_button(id, "Cancel", cx).accessibility_label("Cancel connecting").on_click(cx.listener(
            |this, event: &ClickEvent, window, cx| {
                // It stands where Connect was, so a double click there would end at once what it began.
                if event.click_count() < 2 {
                    this.act(Looking::cancel, window, cx);
                }
            },
        ))
    }

    /// Before looking, and once it has ended.
    fn before(&self, note: Note, cx: &mut Context<Self>) -> AnyElement {
        let starting = matches!(self.look, Look::Starting { .. });
        let button = parts::starts(parts::main("look", "Look for devices"), IconName::Search, starting)
            .track_focus(&self.button)
            .disabled(!matches!(self.name, Some(Ok(_))))
            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)));
        // Connecting is what the page is for while there is no team. Once looking has ended, what it says matters more.
        if self.now.over.is_some() || self.shared.backend.computers().iter().any(|computer| computer.id != HERE) {
            return row("nearby-note", TITLE, note, button, cx).into_any_element();
        }
        let title = div().font_weight(FontWeight::MEDIUM).child(TITLE);
        let text = v_flex().items_center().gap(px(2.)).text_center().child(title).child(say("nearby-note", note, cx));
        v_flex()
            .items_center()
            .py(theme::WIDE)
            .gap(theme::NEAR)
            .child(drawing(cx))
            .child(text)
            .child(button)
            .into_any_element()
    }

    fn list(&self, since: Instant, cx: &mut Context<Self>) -> AnyElement {
        let found = &self.now.found;
        let search = Search { found: !found.is_empty(), waited: since.elapsed(), blocked: self.now.blocked };
        let note = outcome(&self.now.step).unwrap_or_else(|| Ok(searching(search).into()));
        let note = note.map(SharedString::from).map_err(SharedString::from);
        let top = match &self.now.over {
            Some(why) => {
                let ended = over(why).map(SharedString::from).map_err(SharedString::from);
                // How the last attempt ended can say what the person must do now, so it stays beside this.
                match outcome(&self.now.step) {
                    None => self.before(ended, cx),
                    Some(_) => v_flex()
                        .child(say("nearby-ended", note, cx).pt(theme::NEAR))
                        .child(self.before(ended, cx))
                        .into_any_element(),
                }
            }
            None => {
                let looking = parts::badge(Tone::Busy, "Looking", cx);
                let stop = quiet_button("look", "Stop", cx)
                    .track_focus(&self.button)
                    .accessibility_label("Stop looking for devices")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.stop(cx);
                        this.button.focus(window, cx);
                    }));
                row("nearby-note", TITLE, note, h_flex().gap(theme::NEAR).child(looking).child(stop), cx)
                    .into_any_element()
            }
        };
        let calling = match &self.now.step {
            Step::Calling(id) => Some(id.as_str()),
            _ => None,
        };
        let shown = self.now.over.is_none() || calling.is_some();
        let mut rows: Vec<AnyElement> =
            found.iter().filter(|_| shown).map(|one| self.found(one, calling, cx).into_any_element()).collect();
        // It left the list, but may still answer.
        if calling.is_some_and(|id| !found.iter().any(|one| one.id == id)) {
            let cancel = self.cancel("cancel-call", cx);
            rows.push(row("calling", "The other device", Ok(CALLING.into()), cancel, cx).into_any_element());
        }
        if self.now.full && shown {
            let full = say("nearby-full", Ok("The list is full. If the device is missing, use an invite.".into()), cx);
            rows.push(full.py(theme::NEAR).into_any_element());
        }
        // The lines between them reach the edges of the surface, as between the other rows.
        let border = cx.theme().sidebar_accent;
        let rows = rows
            .into_iter()
            .map(|row| div().mx(-theme::NEAR).px(theme::NEAR).border_t_1().border_color(border).child(row));
        v_flex().child(top).children(rows).into_any_element()
    }

    /// One computer that looks too. Its name comes from there, and nothing has proved it.
    fn found(&self, one: &Found, calling: Option<&str>, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = one.id.clone();
        let called = calling == Some(&one.id);
        // The same id for each, so that the focus stays.
        let button = if called {
            self.cancel("act", cx)
        } else {
            let button = quiet_button("act", "Connect", cx).accessibility_label(format!("Connect {}", one.name));
            button
                .on_click(cx.listener(move |this, _, window, cx| this.act(|looking| looking.connect(&id), window, cx)))
        };
        let button = button.disabled(calling.is_some() && !called);
        let note: Vec<&str> = called
            .then_some(CALLING)
            .into_iter()
            .chain(one.same_name.then_some("Your team already has a device with this name."))
            .collect();
        let name = div().truncate().child(format!("\"{}\"", one.name));
        let note = (!note.is_empty()).then(|| say("act-note", Ok(note.join(" ").into()), cx));
        computer(line(name, div().children(note), button), assets::IconName::Monitor, true, cx)
            .id(SharedString::from(one.id.clone()))
    }

    /// The code to type on the other computer, the field for the one that it shows, or that it connects.
    fn attempt(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let title = match &self.now.step {
            Step::Showing { .. } => "Type this code on the other device",
            Step::Typing { .. } => "Type the code that the other device shows",
            _ => "Connecting",
        };
        let (middle, note) = match &self.now.step {
            Step::Showing { code, here, there, removed } => {
                let (drawn, read) = digits(code);
                let number = div()
                    .id("digits")
                    .test_support()
                    .role(Role::Alert)
                    .aria_label(read)
                    .font_family(theme.mono_font_family.clone())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(DIGITS)
                    .line_height(relative(1.25))
                    .child(drawn);
                (number.into_any_element(), Ok(sharing(*here, *there, *removed)))
            }
            Step::Typing { here, there, removed, wrong } => {
                let note = if *wrong == 0 {
                    Ok(sharing(*here, *there, *removed))
                } else {
                    Err("That is not the code. Type it once more.".into())
                };
                (OtpInput::new(&self.code).with_size(Size::Large).into_any_element(), note)
            }
            step => (
                parts::spinner(theme::ICON, theme.muted_foreground).into_any_element(),
                outcome(step).unwrap_or(Ok(String::new())),
            ),
        };
        let cancel = (self.now.step != Step::Connecting).then(|| self.cancel("cancel-code", cx));
        let note = note.map(SharedString::from).map_err(SharedString::from);
        v_flex()
            .id("attempt")
            .test_support()
            .track_focus(&self.showing)
            .role(Role::Group)
            .aria_label(title)
            .items_center()
            .py(theme::WIDE)
            .gap(theme::NEAR)
            .child(div().font_weight(FontWeight::MEDIUM).child(title))
            .child(middle)
            .child(say("sharing", note, cx).max_w(theme::DIALOG_WIDTH).text_center())
            .children(cancel)
            .into_any_element()
    }
}

/// What stands here. An attempt takes the place of the list until both are in one team.
#[derive(PartialEq)]
enum Place {
    List,
    /// After so many wrong codes.
    Field(usize),
    Code,
}

fn place(step: &Step) -> Place {
    match step {
        Step::Typing { wrong, .. } => Place::Field(*wrong),
        Step::Showing { .. } | Step::Connecting => Place::Code,
        Step::Looking | Step::Calling(_) | Step::Connected { .. } | Step::Failed(_) => Place::List,
    }
}

impl Render for Finder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = match &self.look {
            Look::On { .. } if place(&self.now.step) != Place::List => self.attempt(cx),
            Look::On { since, .. } => self.list(*since, cx),
            Look::Off | Look::Starting { .. } => {
                let note = match (&self.failed, &self.name) {
                    (Some(why), _) => {
                        over(&Over::Broken(why.clone())).map(SharedString::from).map_err(SharedString::from)
                    }
                    (None, None) => Ok("Reading the name of this device.".into()),
                    (None, Some(Ok(name))) => {
                        Ok(format!("Everyone on this network will see this device as \"{name}\" for ten minutes.")
                            .into())
                    }
                    (None, Some(Err(why))) => Err(format!("The name of this device cannot be read. {why}").into()),
                };
                self.before(note, cx)
            }
        };
        div().track_focus(&self.focus).child(view)
    }
}
