//! This computer, the other ones of the team, and connecting one more.

use super::super::{Shared, now};
use super::{Note, finish, row, section};
use crate::theme;
use agentmind_desktop::app::{Computer, HERE, Invited};
use agentmind_desktop::settings::{beginning, name_problem, status, time_left};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, SystemTime};

const TICK: Duration = Duration::from_secs(1);
const COPIED: Duration = Duration::from_secs(2);

enum Invite {
    None,
    Making,
    /// Whoever has the code can join, so it is never drawn in full or logged.
    Waiting { code: String, made: SystemTime, copied: bool },
}

pub struct Computers {
    shared: Shared,
    name: Entity<InputState>,
    /// The name as the engine has it. None until it was read.
    saved: Option<Result<String, String>>,
    name_note: Option<Note>,
    team: Vec<Computer>,
    /// The computer that is being removed, or why the last one was not.
    removing: Option<(String, Option<String>)>,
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
        let name = cx.new(|cx| InputState::new(window, cx));
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Paste an invite").masked(true));
        let watch = [
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    // Not while it is empty: the person may be about to write another one.
                    this.name_note = Some(this.written(cx)).filter(|n| !n.is_empty()).and_then(|n| name_problem(&n)).map(|why| Err(why.into()));
                    cx.notify();
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_name(cx),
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
            // Leaving the page keeps a name that was just written, like leaving its field does.
            cx.on_release(|this, cx| {
                if let Some(name) = this.new_name(cx).filter(|name| name_problem(name).is_none()) {
                    let backend = this.shared.backend.clone();
                    this.shared.name.replace(Some(name.clone()));
                    cx.background_spawn(async move {
                        if let Err(e) = backend.set_name(&name) {
                            eprintln!("agentmind: the name of this computer was not saved: {e}");
                        }
                    })
                    .detach();
                }
            }),
        ];
        let ticking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let Ok(waiting) = this.update(cx, |this, cx| this.look(cx)) else { return };
                let Some((backend, code)) = waiting else { continue };
                if let Ok(state) = cx.background_spawn(async move { backend.invited(&code) }).await {
                    let _ = this.update(cx, |this, cx| this.follow(state, cx));
                }
            }
        });
        let mut this = Self {
            shared,
            name,
            saved: None,
            name_note: None,
            team: Vec::new(),
            removing: None,
            invite: Invite::None,
            invite_note: None,
            code,
            joining: false,
            join_note: None,
            _ticking: ticking,
            _watch: watch,
        };
        this.look(cx);
        this.read_name(window, cx);
        this
    }

    /// Takes over who is in the team, and returns the invite that is still to be used.
    fn look(&mut self, cx: &mut Context<Self>) -> Option<(std::sync::Arc<super::super::Backend>, String)> {
        self.team = self.shared.backend.computers();
        cx.notify();
        let Invite::Waiting { code, made, .. } = &self.invite else { return None };
        if time_left(made.elapsed().unwrap_or_default()).is_none() {
            self.follow(Invited::Ended, cx);
            return None;
        }
        Some((self.shared.backend.clone(), code.clone()))
    }

    fn follow(&mut self, state: Invited, cx: &mut Context<Self>) {
        let Invite::Waiting { made, .. } = &self.invite else { return };
        let ran_out = time_left(made.elapsed().unwrap_or_default()).is_none();
        self.invite_note = Some(match state {
            Invited::Waiting => return,
            Invited::Used => Ok("The other computer joined your team.".into()),
            Invited::Ended if ran_out => Err("The invite ran out. Make a new one.".into()),
            Invited::Ended => Err("The invite no longer works, because a computer was removed. Make a new one.".into()),
        });
        self.invite = Invite::None;
        self.team = self.shared.backend.computers();
        cx.notify();
    }

    fn read_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        self.saved = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let name = cx.background_spawn(async move { backend.name() }).await;
            finish(&this, None, cx, |this, window, cx| {
                if let Ok(name) = &name {
                    this.shared.name.replace(Some(name.clone()));
                    this.name.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
                }
                this.saved = Some(name);
                cx.notify();
            });
        })
        .detach();
    }

    fn written(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_string()
    }

    /// What is written, when that is not the name already.
    fn new_name(&self, cx: &App) -> Option<String> {
        let saved = self.saved.as_ref()?.as_ref().ok()?;
        Some(self.written(cx)).filter(|name| name != saved)
    }

    fn save_name(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.new_name(cx) else { return };
        if let Some(why) = name_problem(&name) {
            self.name_note = Some(Err(why.into()));
            return cx.notify();
        }
        let (backend, new) = (self.shared.backend.clone(), name.clone());
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move { backend.set_name(&new) }).await;
            let _ = this.update(cx, |this, cx| {
                this.name_note = Some(match done {
                    Ok(()) => {
                        this.shared.name.replace(Some(name.clone()));
                        this.saved = Some(Ok(name));
                        Ok("Saved. Your team sees this name.".into())
                    }
                    Err(e) => Err(format!("The name was not saved. {e}").into()),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Escape first gives up a name that was not saved, and then leaves Settings.
    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(saved)) = self.saved.clone().filter(|_| self.new_name(cx).is_some()) else { return cx.propagate() };
        self.name.update(cx, |input, cx| input.set_value(saved, window, cx));
        self.name_note = None;
        cx.notify();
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
        let (note, control) = match &self.saved {
            Some(Err(why)) => {
                let again = Button::new("read-again").outline().small().label("Try again").on_click(cx.listener(|this, _, window, cx| this.read_name(window, cx)));
                (Err(format!("The name cannot be read. {why}").into()), again.into_any_element())
            }
            saved => {
                let input = Input::new(&self.name).id("name").aria_label("Name of this computer").disabled(saved.is_none());
                let field = div().w(theme::FIELD).max_w_full().on_action(cx.listener(|this, _: &super::super::Back, window, cx| this.give_up(window, cx))).child(input);
                (self.name_note.clone().unwrap_or(Ok("How your team sees this computer.".into())), field.into_any_element())
            }
        };
        section(Some("This computer"), [row("Name", note, control, cx).into_any_element()], cx)
    }

    fn others(&self, cx: &mut Context<Self>) -> Div {
        let now = now();
        let mut rows = Vec::new();
        for (ix, computer) in self.team.iter().enumerate().filter(|(_, c)| c.id != HERE) {
            let (busy, failed) = match &self.removing {
                Some((id, why)) if *id == computer.id => (why.is_none(), why.clone()),
                _ => (false, None),
            };
            let asked = computer.clone();
            let remove = Button::new(("remove", ix))
                .ghost()
                .small()
                .label(if busy { "Removing" } else { "Remove" })
                .loading(busy)
                .accessibility_label(format!("Remove {}", computer.name))
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_remove(&asked, window, cx)));
            let note = failed.map_or_else(|| Ok(status(computer, &self.team, now).into()), |why| Err(why.into()));
            rows.push(row(computer.name.clone(), note, remove, cx).into_any_element());
        }
        if rows.is_empty() {
            rows.push(row("No other computer yet", Ok("Connect one below. Then you see its sessions here, and can send to them.".into()), div(), cx).into_any_element());
        }
        section(Some("Team"), rows, cx)
    }

    fn connect(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (label, icon, ready) = match &self.invite {
            Invite::None => ("Make invite", None, false),
            Invite::Making => ("Making invite", None, false),
            Invite::Waiting { copied: true, .. } => ("Copied", Some(IconName::Check), true),
            Invite::Waiting { .. } => ("Copy invite", Some(IconName::Copy), true),
        };
        let button = Button::new("invite")
            .primary()
            .label(label)
            .when_some(icon, |button, icon| button.icon(icon))
            .loading(matches!(self.invite, Invite::Making))
            .on_click(cx.listener(|this, _, window, cx| this.press_invite(window, cx)));
        let note = match &self.invite {
            Invite::Waiting { .. } => Ok("Paste it in Settings on the other computer. It works once, while AgentMind is open on both.".into()),
            _ => self.invite_note.clone().unwrap_or(Ok("Make an invite here, and paste it on the other computer.".into())),
        };
        let shown = match &self.invite {
            Invite::Waiting { code, made, .. } if ready => Some(
                h_flex()
                    .pb(theme::NEAR)
                    .gap(theme::NEAR)
                    .text_size(theme::SMALL)
                    .child(div().px(theme::CLOSE).py(px(2.)).rounded(theme::SMALL_RADIUS).bg(theme.background).font_family(theme.mono_font_family.clone()).child(beginning(code)))
                    .child(div().text_color(theme.muted_foreground).font_features(theme::numbers()).child(time_left(made.elapsed().unwrap_or_default()).unwrap_or_default())),
            ),
            _ => None,
        };
        let invite = v_flex().child(row("Invite a computer", note, button, cx)).children(shown);

        let empty = self.code.read(cx).value().trim().is_empty();
        let paste = h_flex()
            .gap(theme::CLOSE)
            .child(div().w(theme::FIELD).flex_shrink_1().child(Input::new(&self.code).id("code").aria_label("Invite").disabled(self.joining)))
            .child(
                Button::new("join")
                    .outline()
                    .label(if self.joining { "Joining" } else { "Join" })
                    .loading(self.joining)
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.join(window, cx))),
            );
        let note = match self.joining {
            true => Ok("Connecting to the other computer.".into()),
            false => self.join_note.clone().unwrap_or(Ok("Paste an invite that was made on another computer.".into())),
        };
        let join = row("Join with an invite", note, paste, cx);
        let shares = "Computers in a team share all their sessions, directly and encrypted. What was shared cannot be taken back.";
        section(Some("Connect a computer"), [invite.into_any_element(), join.into_any_element()], cx)
            .child(div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(shares))
    }
}

impl Render for Computers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w_full().gap(px(32.)).child(self.here(cx)).child(self.others(cx)).child(self.connect(cx))
    }
}
