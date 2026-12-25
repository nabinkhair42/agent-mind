//! The computers of the team, this one first, and connecting one more.

mod nearby;

use super::super::parts::{self, Tone};
use super::super::{Back, Shared, now, session_menu::{loses, roomy, row as menu_row}};
use super::{Note, Page, card, finish, heading, quiet_button, row};
use crate::theme;
use agentmind_desktop::app::{Computer, HERE, Invited, Link, Reach, THIS_COMPUTER, only_nearby};
use agentmind_desktop::settings::{beginning, name_problem, status, time_left};
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;
use nearby::Finder;
use std::time::{Duration, SystemTime};

const TICK: Duration = Duration::from_secs(1);
const COPIED: Duration = Duration::from_secs(2);
const CONNECTED: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Disconnect,
    Reconnect,
    /// Whether it is the person's own.
    Mine(bool),
    Remove,
}

enum Invite {
    None,
    Making,
    /// Whoever has the code can join, so it is never drawn in full or logged.
    Waiting { code: String, made: SystemTime, copied: bool },
}

pub struct Computers {
    shared: Shared,
    /// The name of this computer. None until it was read.
    name: Option<Result<String, String>>,
    name_field: Entity<InputState>,
    renaming: bool,
    /// Why the name in the field was not taken.
    name_problem: Option<String>,
    /// The button to rename, which gets the focus back.
    rename: FocusHandle,
    /// The button for the invite, which gets it when Cancel goes away.
    inviting: FocusHandle,
    team: Vec<Computer>,
    /// What is being done with which computer, or why that failed.
    doing: Option<(String, Act, Option<String>)>,
    /// The two ways to connect are shown. Always so without a team.
    connecting: bool,
    /// Connecting to one on the same network.
    finder: Entity<Finder>,
    invite: Invite,
    invite_note: Option<Note>,
    code: Entity<InputState>,
    joining: bool,
    join_note: Option<Note>,
    _ticking: Task<()>,
    _watch: [Subscription; 3],
}

impl Computers {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_field = cx.new(|cx| InputState::new(window, cx));
        // Masked, because an invite is a secret.
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Paste an invite").masked(true));
        let finder = cx.new(|cx| Finder::new(shared.clone(), window, cx));
        let watch = [
            cx.observe(&finder, |this, finder, cx| {
                // Without a team until now, the way to connect would close and take its news with it.
                this.connecting |= finder.read(cx).is_open();
                this.look(cx);
            }),
            cx.subscribe_in(&name_field, window, |this, field, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    // Not while it is empty: the person may be about to write another one.
                    let name = field.read(cx).value();
                    this.name_problem = name_problem(&name).filter(|_| !name.trim().is_empty());
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save_name(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&code, window, |this, code, event: &InputEvent, window, cx| match event {
                InputEvent::Change if !code.read(cx).value().is_empty() => {
                    this.join_note = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.join(window, cx),
                _ => {}
            }),
        ];
        let ticking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let Ok(asked) = this.update(cx, |this, cx| {
                    this.look(cx);
                    let Invite::Waiting { code, .. } = &this.invite else { return None };
                    Some((this.shared.backend.clone(), code.clone()))
                }) else {
                    return;
                };
                let Some((backend, code)) = asked else { continue };
                if let Ok(state) = cx.background_spawn(async move { backend.invited(&code) }).await {
                    let _ = this.update(cx, |this, cx| this.follow(state, cx));
                }
            }
        });
        let mut this = Self {
            shared,
            name: None,
            name_field,
            renaming: false,
            name_problem: None,
            rename: cx.focus_handle(),
            inviting: cx.focus_handle(),
            team: Vec::new(),
            doing: None,
            connecting: false,
            finder,
            invite: Invite::None,
            invite_note: None,
            code,
            joining: false,
            join_note: None,
            _ticking: ticking,
            _watch: watch,
        };
        this.look(cx);
        this.read_name(cx);
        this
    }

    /// Takes over who is in the team. It is in memory, so this costs nothing.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.team = self.shared.backend.computers().into_iter().filter(|c| c.id != HERE).collect();
        cx.notify();
    }

    /// What became of the invite on the page.
    fn follow(&mut self, state: Invited, cx: &mut Context<Self>) {
        let Invite::Waiting { made, .. } = &self.invite else { return };
        let ran_out = time_left(made.elapsed().unwrap_or_default()).is_none();
        self.invite_note = Some(match state {
            Invited::Waiting | Invited::Member if !ran_out => return,
            Invited::Used => Ok("The invite was used. The new device is in the list.".into()),
            _ if ran_out => Err("The invite ran out after ten minutes. Make a new one.".into()),
            _ => Err("The invite no longer works, because a device was removed. Make a new one.".into()),
        });
        // Without a team until now, the way to connect would close and take this news with it.
        self.connecting = true;
        self.invite = Invite::None;
        self.look(cx);
    }

    fn read_name(&mut self, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        self.name = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let name = cx.background_spawn(async move { backend.name() }).await;
            let _ = this.update(cx, |this, cx| this.take_name(name, cx));
        })
        .detach();
    }

    fn take_name(&mut self, name: Result<String, String>, cx: &mut Context<Self>) {
        if let Ok(name) = &name {
            self.shared.name.replace(Some(name.clone()));
            self.finder.update(cx, |finder, cx| finder.read_name(cx));
        }
        self.name = Some(name);
        cx.notify();
    }

    fn start_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(name)) = self.name.clone() else { return };
        (self.renaming, self.name_problem) = (true, None);
        self.name_field.update(cx, |field, cx| {
            field.set_value(name, window, cx);
            field.focus(window, cx);
        });
        window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
        cx.notify();
    }

    fn stop_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.renaming, self.name_problem) = (false, None);
        self.rename.focus(window, cx);
        cx.notify();
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_field.read(cx).value().trim().to_string();
        self.name_problem = name_problem(&name);
        if self.name_problem.is_some() {
            return cx.notify();
        }
        if self.name == Some(Ok(name.clone())) {
            return self.stop_renaming(window, cx);
        }
        let (backend, new) = (self.shared.backend.clone(), name.clone());
        cx.spawn_in(window, async move |this, cx| {
            let done = cx.background_spawn(async move { backend.set_name(&new) }).await;
            let failed = done.err().map(|e| format!("The name was not saved. {e}"));
            finish(&this, failed.clone(), cx, |this, window, cx| {
                if failed.is_none() {
                    this.take_name(Ok(name), cx);
                    this.stop_renaming(window, cx);
                }
                this.name_problem = failed;
                cx.notify();
            });
        })
        .detach();
    }

    fn press_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.invite {
            Invite::Making => {}
            Invite::None => self.make_invite(window, cx),
            Invite::Waiting { code, copied, .. } => {
                cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                *copied = true;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(COPIED).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Invite::Waiting { copied, .. } = &mut this.invite {
                            *copied = false;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
    }

    fn cancel_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Invite::Waiting { code, .. } = &self.invite else { return };
        let (backend, code) = (self.shared.backend.clone(), code.clone());
        cx.spawn_in(window, async move |this, cx| {
            let asked = code.clone();
            let became = cx.background_spawn(async move { backend.cancel_invite(&asked) });
            let note: Note = match became.await {
                Ok(Invited::Ended | Invited::Member) => Ok("The invite was cancelled. Nobody can join with it.".into()),
                Ok(Invited::Used) => Ok("A device already joined with it.".into()),
                Ok(Invited::Waiting) => Err("The invite was not cancelled. Try again.".into()),
                Err(why) => Err(format!("The invite was not cancelled. {why}").into()),
            };
            let failed = note.as_ref().err().map(ToString::to_string);
            finish(&this, failed, cx, |this, window, cx| {
                if !matches!(&this.invite, Invite::Waiting { code: now, .. } if *now == code) {
                    return;
                }
                if note.is_ok() {
                    // Stays open for the news when the first computer has just joined.
                    (this.invite, this.connecting) = (Invite::None, true);
                    this.inviting.focus(window, cx);
                }
                this.invite_note = Some(note);
                this.look(cx);
            });
        })
        .detach();
    }

    fn make_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        (self.invite, self.invite_note) = (Invite::Making, None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let made = cx.background_spawn(async move { backend.invite() }).await;
            finish(&this, None, cx, |this, _, cx| {
                (this.invite, this.invite_note) = match made {
                    Ok(code) => (Invite::Waiting { code, made: SystemTime::now(), copied: false }, None),
                    Err(e) => (Invite::None, Some(Err(format!("No invite was made. {e}").into()))),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, code) = (self.shared.backend.clone(), self.code.read(cx).value().to_string());
        if self.joining || code.trim().is_empty() {
            return;
        }
        (self.joining, self.join_note) = (true, None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let joined = cx.background_spawn(async move { backend.join(&code) }).await;
            let failed = joined.as_ref().err().map(|e| format!("This device did not join. {e}"));
            finish(&this, failed, cx, |this, window, cx| {
                this.joining = false;
                this.join_note = Some(match joined {
                    Ok(name) => {
                        this.code.update(cx, |code, cx| code.set_value("", window, cx));
                        this.connecting = true;
                        Ok(format!("Joined the team of {name}.").into())
                    }
                    Err(e) => Err(e.into()),
                });
                this.look(cx);
            });
        })
        .detach();
    }

    fn ask_to_remove(&mut self, computer: &Computer, window: &mut Window, cx: &mut Context<Self>) {
        let (this, id, name) = (cx.entity().downgrade(), computer.id.clone(), computer.name.clone());
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, id) = (this.clone(), id.clone());
            let about = "It leaves the whole team for good, and keeps what it already has.";
            parts::asking_to_lose(alert, format!("Remove {name} from the team?"), about, "Remove", cx).on_ok(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.act(id.clone(), Act::Remove, window, cx));
                true
            })
        });
    }

    /// Agents then do what comes from there without a second thought, so the person says so on purpose.
    fn ask_if_mine(&mut self, computer: &Computer, window: &mut Window, cx: &mut Context<Self>) {
        let (this, id, name) = (cx.entity().downgrade(), computer.id.clone(), computer.name.clone());
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, id) = (this.clone(), id.clone());
            let about = "Agents here then take its prompts as if you typed them on this device, and the files of their sessions open there. Do the same on the other device, so that it works both ways.";
            parts::asking(alert, format!("Is {name} your own device?"), about, "It is mine", cx).on_ok(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.act(id.clone(), Act::Mine(true), window, cx));
                true
            })
        });
    }

    fn act(&mut self, id: String, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        self.doing = Some((id.clone(), act, None));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let asked = id.clone();
            let done = cx.background_spawn(async move {
                match act {
                    Act::Disconnect => backend.disconnect(&asked),
                    Act::Reconnect => backend.reconnect(&asked),
                    Act::Mine(mine) => backend.set_mine(&asked, mine),
                    Act::Remove => backend.remove(&asked),
                }
            });
            let not = match act {
                Act::Disconnect => "It was not disconnected.",
                Act::Reconnect => "It was not connected.",
                Act::Mine(_) => "Nothing was changed.",
                Act::Remove => "It was not removed.",
            };
            let failed = done.await.err().map(|e| format!("{not} {e}"));
            finish(&this, failed.clone(), cx, |this, _, cx| {
                // The person may have begun something with another one since.
                if this.doing.as_ref().is_some_and(|(now, ..)| *now == id) {
                    this.doing = failed.map(|why| (id, act, Some(why)));
                }
                this.look(cx);
            });
        })
        .detach();
    }

    fn here(&self, cx: &mut Context<Self>) -> Div {
        if self.renaming {
            let field = Input::new(&self.name_field).id("name").aria_label("Name of this device").small();
            let note = self.name_problem.clone().map_or(Ok("Your team sees this name.".into()), |why| Err(why.into()));
            let done = h_flex()
                .gap(theme::CLOSE)
                .child(parts::small(quiet_button("cancel", "Cancel", cx)).on_click(cx.listener(|this, _, window, cx| this.stop_renaming(window, cx))))
                .child(parts::small(parts::main("save", "Save")).on_click(cx.listener(|this, _, window, cx| this.save_name(window, cx))));
            // Escape gives up the new name first, and leaves Settings the next time.
            return computer(row("here", field, note, done, cx), assets::IconName::Laptop, true, cx).on_action(cx.listener(|this, _: &Back, window, cx| this.stop_renaming(window, cx)));
        }
        let (name, note, control) = match &self.name {
            None => (THIS_COMPUTER, Ok("Reading its name.".into()), None),
            Some(Ok(name)) => {
                let this = cx.entity().downgrade();
                let rename = more("more-here", name, cx).track_focus(&self.rename).dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new("Rename").icon(roomy(Icon::new(assets::IconName::Pencil))).on_click(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| this.start_renaming(window, cx));
                    }))
                });
                let note = if self.team.is_empty() { "Your team will see this name." } else { THIS_COMPUTER };
                (name.as_str(), Ok(note.into()), Some(rename.into_any_element()))
            }
            Some(Err(why)) => {
                let again = parts::small(quiet_button("again", "Try again", cx)).on_click(cx.listener(|this, _, _, cx| this.read_name(cx)));
                (THIS_COMPUTER, Err(format!("Its name cannot be read. {why}").into()), Some(again.into_any_element()))
            }
        };
        computer(row("here", div().truncate().child(name.to_string()), note, h_flex().children(control), cx), assets::IconName::Laptop, true, cx)
    }

    fn list(&self, cx: &mut Context<Self>) -> Div {
        let now = now();
        let mut rows = vec![self.here(cx).into_any_element()];
        for (ix, other) in self.team.iter().enumerate() {
            let (busy, failed) = match &self.doing {
                Some((id, act, why)) if *id == other.id => (why.is_none().then_some(*act), why.clone()),
                _ => (None, None),
            };
            let link = self.shared.backend.link(&other.id);
            let (word, note) = status(other, &link, now);
            let word = match busy {
                Some(Act::Disconnect) => "Disconnecting",
                Some(Act::Reconnect) => "Connecting",
                Some(Act::Remove) => "Removing",
                Some(Act::Mine(_)) | None => word,
            };
            let reconnect = (link == Link::Disconnected).then(|| {
                let (id, name) = (other.id.clone(), format!("Reconnect {}", other.name));
                parts::small(quiet_button(("reconnect", ix), "Reconnect", cx)).accessibility_label(name).loading(busy == Some(Act::Reconnect)).disabled(busy.is_some()).on_click(
                    cx.listener(move |this, _, window, cx| this.act(id.clone(), Act::Reconnect, window, cx)),
                )
            });
            let (this, asked, apart) = (cx.entity().downgrade(), other.clone(), link.apart());
            let working = matches!(busy, Some(Act::Disconnect | Act::Remove));
            let more = more(("more", ix), &other.name, cx).loading(working).disabled(busy.is_some()).dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let (this, asked) = (this.clone(), asked.clone());
                let mine = {
                    let (this, asked) = (this.clone(), asked.clone());
                    menu_row((if asked.mine { "Not my device" } else { "My device" }, assets::IconName::Laptop.into()), "", None, None).on_click(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| match asked.mine {
                            true => this.act(asked.id.clone(), Act::Mine(false), window, cx),
                            false => this.ask_if_mine(&asked, window, cx),
                        });
                    })
                };
                let menu = menu.item(mine);
                let menu = if apart { menu } else {
                    let (this, id) = (this.clone(), asked.id.clone());
                    menu.item(menu_row(("Disconnect", assets::IconName::Unplug.into()), "", None, None).on_click(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| this.act(id.clone(), Act::Disconnect, window, cx));
                    }))
                };
                menu.item(loses("Remove", assets::IconName::Trash, cx).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.ask_to_remove(&asked, window, cx));
                }))
            });
            let state = h_flex().gap(theme::NEAR).children(reconnect).child(state(word, &link, cx)).child(more);
            let note = if other.mine { format!("Your device · {note}") } else { note };
            let note = self.shared.backend.older(&other.id).map_or(note.clone(), |older| format!("{note} · {older}"));
            let note = failed.map_or_else(|| Ok(note.into()), |why| Err(why.into()));
            let id = ElementId::Name(other.id.clone().into());
            rows.push(computer(row(id, div().truncate().child(other.name.clone()), note, state, cx), assets::IconName::Monitor, link.online(), cx).into_any_element());
        }
        if self.team.is_empty() {
            return card("This device", None, rows, None, cx);
        }
        let button = match self.connecting {
            true => quiet_button("connect", "Done", cx),
            false => parts::main("connect", "Connect a device").icon(assets::IconName::Plug),
        };
        let button = parts::small(button).on_click(cx.listener(|this, _, window, cx| {
            this.connecting ^= true;
            (this.invite_note, this.join_note) = (None, None);
            // Nobody sees this computer once the card is gone.
            this.finder.update(cx, |finder, cx| finder.stop(cx));
            // A pasted invite is a secret too.
            if !this.joining {
                this.code.update(cx, |code, cx| code.set_value("", window, cx));
            }
            cx.notify();
        }));
        card("Team", Some(button.into_any_element()), rows, None, cx)
    }

    fn connect(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (label, icon) = match &self.invite {
            Invite::None => ("Make invite", IconName::Plus),
            Invite::Making => ("Making invite", IconName::Plus),
            Invite::Waiting { copied: true, .. } => ("Copied", IconName::Check),
            Invite::Waiting { .. } => ("Copy invite", IconName::Copy),
        };
        let button = parts::starts(quiet_button("invite", label, cx), icon, matches!(self.invite, Invite::Making))
            .track_focus(&self.inviting)
            .w(theme::INVITE)
            .on_click(cx.listener(|this, _, window, cx| this.press_invite(window, cx)));
        let cancel = matches!(self.invite, Invite::Waiting { .. })
            .then(|| quiet_button("cancel-invite", "Cancel", cx).accessibility_label("Cancel the invite").on_click(cx.listener(|this, _, window, cx| this.cancel_invite(window, cx))));
        let button = h_flex().gap(theme::CLOSE).children(cancel).child(button);
        let (note, shown) = match &self.invite {
            Invite::Waiting { code, made, .. } => {
                let (age, limit) = (made.elapsed().unwrap_or_default(), only_nearby(code));
                let code = div().px(theme::CLOSE).py(px(2.)).rounded(theme::SMALL_RADIUS).bg(theme.muted).font_family(theme.mono_font_family.clone()).child(beginning(code));
                let left = div().text_color(theme.muted_foreground).font_features(theme::numbers()).child(format!("{} · keep AgentMind open", time_left(age).unwrap_or_default()));
                let shown = h_flex().flex_wrap().gap_x(theme::NEAR).gap_y(theme::TIGHT).text_size(theme::SMALL).child(code).child(left);
                let how = match (limit, self.shared.backend.reach()) {
                    // That stays so when the internet is back.
                    (Some(limit), _) => limit,
                    // Sooner it may only not be connected yet.
                    (None, Reach::Nearby) if age > CONNECTED => "Without internet, it only works on this network.",
                    _ => "Paste it on the other device. It works once.",
                };
                (self.invite_note.clone().unwrap_or(Ok(how.into())), Some(shown))
            }
            _ => (self.invite_note.clone().unwrap_or(Ok("For a device on another network. Paste it there.".into())), None),
        };
        let invite = v_flex().child(row("invite-note", "Invite another device", note, button, cx)).children(shown.map(|shown| shown.pb(theme::NEAR)));

        let empty = self.code.read(cx).value().trim().is_empty();
        let paste = h_flex()
            .gap(theme::CLOSE)
            .child(div().w(theme::FIELD).flex_shrink_1().child(Input::new(&self.code).id("code").aria_label("Invite").disabled(self.joining)))
            .child(
                parts::starts(quiet_button("join", if self.joining { "Joining" } else { "Join" }, cx), assets::IconName::LogIn, self.joining)
                    .w(theme::JOIN)
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.join(window, cx))),
            );
        let note = match self.joining {
            true => Ok("Connecting to the other device.".into()),
            false => self.join_note.clone().unwrap_or(Ok("Paste the invite that was made on the other device.".into())),
        };
        let join = row("join-note", "Join with an invite", note, paste, cx);
        let shares = "Connected devices see all of each other's sessions, and each keeps its copy. The connection is encrypted.";
        card("Connect a device", None, [self.finder.clone().into_any_element(), invite.into_any_element(), join.into_any_element()], Some(shares), cx)
    }
}

/// A row with a computer's icon before it, clearer while it is online: a laptop for this one, a monitor for another.
fn computer(row: Div, icon: assets::IconName, online: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let icon = Icon::new(icon).with_size(theme::ICON).flex_none();
    let icon = icon.text_color(if online { theme.foreground } else { theme.muted_foreground });
    h_flex().gap(theme::NEAR).child(icon).child(row.flex_1().min_w_0())
}

fn state(word: &'static str, link: &Link, cx: &App) -> Div {
    let tone = match link {
        _ if matches!(word, "Connecting" | "Disconnecting" | "Removing") => Tone::Busy,
        _ if link.online() => Tone::Good,
        // Only a new invite helps.
        Link::Removed => Tone::You,
        _ => Tone::Calm,
    };
    parts::badge(tone, word, cx)
}

/// The button for what is seldom done with a computer.
fn more(id: impl Into<ElementId>, name: &str, cx: &App) -> Button {
    let icon = Icon::new(IconName::Ellipsis).text_color(cx.theme().muted_foreground);
    parts::icon(id, icon, "More").accessibility_label(format!("More for {name}"))
}

/// Two computers that are not connected yet.
fn drawing(cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    let device = |icon: assets::IconName| Icon::new(icon).with_size(theme::DRAWING);
    let between = Icon::new(IconName::Ellipsis).with_size(theme::ICON).text_color(quiet);
    h_flex().gap(theme::TIGHT).child(device(assets::IconName::Laptop)).child(between).child(device(assets::IconName::Monitor))
}

impl Render for Computers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let alone = self.team.is_empty();
        let connect = (alone || self.connecting).then(|| self.connect(cx));
        let cards = v_flex().gap(theme::NEAR);
        // Connecting is what this page is for while there is no team.
        let cards = if alone { cards.children(connect).child(self.list(cx)) } else { cards.child(self.list(cx)).children(connect) };
        v_flex().w_full().child(heading(Page::Computers, cx)).child(cards)
    }
}
