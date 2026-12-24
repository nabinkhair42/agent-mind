//! The computers of the team, this one first, and connecting one more.

use super::super::{Back, Shared, now};
use super::{Note, Page, card, finish, heading, row};
use crate::theme;
use agentmind_desktop::app::{Computer, HERE, Invited, Reach, THIS_COMPUTER};
use agentmind_desktop::settings::{beginning, name_problem, status, time_left};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, SystemTime};

const TICK: Duration = Duration::from_secs(1);
const COPIED: Duration = Duration::from_secs(2);
const CONNECTED: Duration = Duration::from_secs(20);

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
    /// The computer that is being removed, or why it was not.
    removing: Option<(String, Option<String>)>,
    /// The two ways to connect are shown. Always so without a team.
    connecting: bool,
    invite: Invite,
    invite_note: Option<Note>,
    code: Entity<InputState>,
    joining: bool,
    join_note: Option<Note>,
    _ticking: Task<()>,
    _watch: [Subscription; 2],
}

impl Computers {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_field = cx.new(|cx| InputState::new(window, cx));
        // Masked, because an invite is a secret.
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Paste an invite").masked(true));
        let watch = [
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
            removing: None,
            connecting: false,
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
            Invited::Waiting if !ran_out => return,
            Invited::Used => Ok("The invite was used. The new computer is in the list.".into()),
            _ if ran_out => Err("The invite ran out after ten minutes. Make a new one.".into()),
            _ => Err("The invite no longer works, because a computer was removed. Make a new one.".into()),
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
            let became = cx.background_spawn(async move {
                backend.cancel_invite(&asked);
                backend.invited(&asked)
            });
            let note: Note = match became.await {
                Ok(Invited::Ended) => Ok("The invite was cancelled. Nobody can join with it.".into()),
                Ok(Invited::Used) => Ok("A computer already joined with it.".into()),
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
            let failed = joined.as_ref().err().map(|e| format!("This computer did not join. {e}"));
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
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, id) = (this.clone(), id.clone());
            alert
                .title(format!("Remove {name} from the team?"))
                .description("This is for good, on every computer of the team. It keeps what it already has, and needs a new invite to come back.")
                .confirm()
                .ok_text("Remove")
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.remove(id.clone(), window, cx));
                    true
                })
        });
    }

    fn remove(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        self.removing = Some((id.clone(), None));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let asked = id.clone();
            let removed = cx.background_spawn(async move { backend.remove(&asked) }).await;
            let failed = removed.err().map(|e| format!("It was not removed. {e}"));
            finish(&this, failed.clone(), cx, |this, _, cx| {
                this.removing = failed.map(|why| (id, Some(why)));
                this.look(cx);
            });
        })
        .detach();
    }

    fn here(&self, cx: &mut Context<Self>) -> Div {
        if self.renaming {
            let field = Input::new(&self.name_field).id("name").aria_label("Name of this computer").small();
            let note = self.name_problem.clone().map_or(Ok("Your team sees this name.".into()), |why| Err(why.into()));
            let done = h_flex()
                .gap(theme::TIGHT)
                .child(Button::new("cancel").ghost().small().label("Cancel").on_click(cx.listener(|this, _, window, cx| this.stop_renaming(window, cx))))
                .child(Button::new("save").outline().small().label("Save").on_click(cx.listener(|this, _, window, cx| this.save_name(window, cx))));
            // Escape gives up the new name first, and leaves Settings the next time.
            return computer(row("here", field, note, done, cx), true, cx).on_action(cx.listener(|this, _: &Back, window, cx| this.stop_renaming(window, cx)));
        }
        let button = |id: &'static str| Button::new(id).ghost().small();
        let (name, note, control) = match &self.name {
            None => (THIS_COMPUTER, Ok("Reading its name.".into()), None),
            Some(Ok(name)) => {
                let rename = button("rename").label("Rename").track_focus(&self.rename).on_click(cx.listener(|this, _, window, cx| this.start_renaming(window, cx)));
                (name.as_str(), Ok(THIS_COMPUTER.into()), Some(rename))
            }
            Some(Err(why)) => {
                let again = button("again").label("Try again").on_click(cx.listener(|this, _, _, cx| this.read_name(cx)));
                (THIS_COMPUTER, Err(format!("Its name cannot be read. {why}").into()), Some(again))
            }
        };
        computer(row("here", div().truncate().child(name.to_string()), note, h_flex().children(control), cx), true, cx)
    }

    fn list(&self, cx: &mut Context<Self>) -> Div {
        let now = now();
        let mut rows = vec![self.here(cx).into_any_element()];
        for (ix, other) in self.team.iter().enumerate() {
            let (busy, failed) = match &self.removing {
                Some((id, why)) if *id == other.id => (why.is_none(), why.clone()),
                _ => (false, None),
            };
            let asked = other.clone();
            let remove = Button::new(("remove", ix))
                .ghost()
                .small()
                .label(if busy { "Removing" } else { "Remove" })
                .loading(busy)
                .accessibility_label(format!("Remove {}", other.name))
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_remove(&asked, window, cx)));
            let link = self.shared.backend.link(&other.id);
            let note = failed.map_or_else(|| Ok(status(other, &link, &self.team, now).into()), |why| Err(why.into()));
            let id = ElementId::Name(other.id.clone().into());
            rows.push(computer(row(id, div().truncate().child(other.name.clone()), note, remove, cx), link.online(), cx).into_any_element());
        }
        let foot = self.team.is_empty().then_some("No other computer yet. Connect one to see its sessions here, and to send to them.");
        card("Team", None, rows, foot, cx)
    }

    fn connect(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (label, icon) = match &self.invite {
            Invite::None => ("Make invite", None),
            Invite::Making => ("Making invite", None),
            Invite::Waiting { copied: true, .. } => ("Copied", Some(IconName::Check)),
            Invite::Waiting { .. } => ("Copy invite", Some(IconName::Copy)),
        };
        let button = Button::new("invite")
            .track_focus(&self.inviting)
            .primary()
            .w(theme::INVITE)
            .label(label)
            .when_some(icon, |button, icon| button.icon(icon))
            .loading(matches!(self.invite, Invite::Making))
            .on_click(cx.listener(|this, _, window, cx| this.press_invite(window, cx)));
        let cancel = matches!(self.invite, Invite::Waiting { .. })
            .then(|| Button::new("cancel-invite").ghost().label("Cancel").accessibility_label("Cancel the invite").on_click(cx.listener(|this, _, window, cx| this.cancel_invite(window, cx))));
        let button = h_flex().gap(theme::TIGHT).children(cancel).child(button);
        let (note, shown) = match &self.invite {
            Invite::Waiting { code, made, .. } => {
                let age = made.elapsed().unwrap_or_default();
                let code = div().px(theme::CLOSE).py(px(2.)).rounded(theme::SMALL_RADIUS).bg(theme.muted).font_family(theme.mono_font_family.clone()).child(beginning(code));
                let left = div().text_color(theme.muted_foreground).font_features(theme::numbers()).child(format!("{} · keep AgentMind open on both computers", time_left(age).unwrap_or_default()));
                let shown = h_flex().pb(theme::NEAR).gap(theme::NEAR).text_size(theme::SMALL).child(code).child(left);
                let how = match self.shared.backend.reach() {
                    // Sooner it may only not be connected yet.
                    Reach::Nearby if age > CONNECTED => "The internet cannot be reached, so only a computer on the same network can join.",
                    _ => "Paste it in Settings on the other computer. It works once.",
                };
                (self.invite_note.clone().unwrap_or(Ok(how.into())), Some(shown))
            }
            _ => (self.invite_note.clone().unwrap_or(Ok("Make an invite here, then paste it in Settings on the other computer.".into())), None),
        };
        let invite = v_flex().child(row("invite-note", "Invite another computer", note, button, cx)).children(shown);

        let empty = self.code.read(cx).value().trim().is_empty();
        let paste = h_flex()
            .gap(theme::CLOSE)
            .child(div().w(theme::FIELD).flex_shrink_1().child(Input::new(&self.code).id("code").aria_label("Invite").disabled(self.joining)))
            .child(
                Button::new("join")
                    .outline()
                    .w(theme::JOIN)
                    .label(if self.joining { "Joining" } else { "Join" })
                    .loading(self.joining)
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.join(window, cx))),
            );
        let note = match self.joining {
            true => Ok("Connecting to the other computer.".into()),
            false => self.join_note.clone().unwrap_or(Ok("Paste an invite that was made on another computer.".into())),
        };
        let join = row("join-note", "Join with an invite", note, paste, cx);
        let shares = "Computers in a team share all their sessions, directly and encrypted. What was shared cannot be taken back.";
        card("Connect a computer", None, [invite.into_any_element(), join.into_any_element()], Some(shares), cx)
    }
}

/// A row with a computer's icon before it, clearer while it is online.
fn computer(row: Div, online: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let icon = Icon::new(assets::IconName::Laptop).with_size(theme::ICON).flex_none();
    let icon = icon.text_color(if online { theme.foreground } else { theme.muted_foreground });
    h_flex().gap(theme::NEAR).child(icon).child(row.flex_1().min_w_0())
}

impl Render for Computers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let alone = self.team.is_empty();
        let button = Button::new("connect");
        let button = match self.connecting {
            true => button.ghost().label("Done"),
            false => button.primary().label("Connect a computer"),
        };
        let button = button.on_click(cx.listener(|this, _, window, cx| {
            this.connecting ^= true;
            (this.invite_note, this.join_note) = (None, None);
            // A pasted invite is a secret too.
            if !this.joining {
                this.code.update(cx, |code, cx| code.set_value("", window, cx));
            }
            cx.notify();
        }));
        let connect = (alone || self.connecting).then(|| self.connect(cx));
        v_flex()
            .w_full()
            .child(heading(Page::Computers, (!alone).then_some(button)))
            .child(v_flex().gap(theme::APART).child(self.list(cx)).children(connect))
    }
}
