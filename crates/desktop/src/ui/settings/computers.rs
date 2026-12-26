//! The computers of the team, this one first, and connecting one more.

mod drawn;
mod nearby;

use super::super::Shared;
use super::super::parts::{self};
use super::{Note, finish};
use agentmind_desktop::app::{Computer, HERE, Invited};
use agentmind_desktop::settings::{name_problem, time_left};
use drawn::{computer, drawing};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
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
    Waiting {
        code: String,
        made: SystemTime,
        copied: bool,
    },
}

/// What is being done with which computer, or why that failed.
struct Doing {
    id: String,
    act: Act,
    failed: Option<String>,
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
    doing: Option<Doing>,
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
        let this = cx.entity().downgrade();
        let id = computer.id.clone();
        let name = computer.name.clone();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, id) = (this.clone(), id.clone());
            let about = "It leaves the whole team for good, and keeps what it already has.";
            parts::asking_to_lose(alert, format!("Remove {name} from the team?"), about, "Remove", cx).on_ok(
                move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.act(id.clone(), Act::Remove, window, cx));
                    true
                },
            )
        });
    }

    /// Agents then do what comes from there without a second thought, so the person says so on purpose.
    fn ask_if_mine(&mut self, computer: &Computer, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let id = computer.id.clone();
        let name = computer.name.clone();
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
        self.doing = Some(Doing { id: id.clone(), act, failed: None });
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
                if this.doing.as_ref().is_some_and(|now| now.id == id) {
                    this.doing = failed.map(|why| Doing { id, act, failed: Some(why) });
                }
                this.look(cx);
            });
        })
        .detach();
    }
}
