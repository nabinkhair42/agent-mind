use super::{Act, CONNECTED, Computers, Doing, Invite};
use crate::theme;
use crate::ui::parts::{self, Tone};
use crate::ui::popup::{Item, Opens, Row};
use crate::ui::settings::{Page, card, heading, row};
use crate::ui::{Back, now};
use agentmind_desktop::app::{Computer, Link, Reach, THIS_COMPUTER, only_nearby};
use agentmind_desktop::settings::{beginning, status, time_left};
use agentmind_desktop::share::{CONNECTING, gets};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

impl Computers {
    fn here(&self, cx: &mut Context<Self>) -> Div {
        if self.renaming {
            let field = Input::new(&self.name_field).id("name").aria_label("Name of this device").small();
            let note = self.name_problem.clone().map_or(Ok("Your team sees this name.".into()), |why| Err(why.into()));
            let done = h_flex()
                .gap(theme::CLOSE)
                .child(
                    parts::small(parts::normal("cancel", "Cancel"))
                        .on_click(cx.listener(|this, _, window, cx| this.stop_renaming(window, cx))),
                )
                .child(
                    parts::small(parts::main("save", "Save"))
                        .on_click(cx.listener(|this, _, window, cx| this.save_name(window, cx))),
                );
            // Escape gives up the new name first, and leaves Settings the next time.
            return computer(row("here", field, note, done, cx), assets::IconName::Laptop, true, cx)
                .on_action(cx.listener(|this, _: &Back, window, cx| this.stop_renaming(window, cx)));
        }
        let shown = |name: &str, note: Result<SharedString, SharedString>, control: Option<AnyElement>| {
            row("here", div().truncate().child(name.to_string()), note, h_flex().children(control), cx)
        };
        let row = match &self.name {
            None => shown(THIS_COMPUTER, Ok("Reading its name.".into()), None),
            Some(Ok(name)) => {
                let rows = |this: &Entity<Self>, _: &mut App| {
                    let this = this.clone();
                    vec![Row::Item(Item::new("Rename", assets::IconName::Pencil, move |window, cx| {
                        this.update(cx, |this, cx| this.start_renaming(window, cx))
                    }))]
                };
                let rename = Opens::new("more-here", "This device", &cx.entity(), rows, more("more-here", name, cx))
                    .focus(&self.rename)
                    .anchor(Anchor::TopRight);
                let note = if self.team.is_empty() { "" } else { THIS_COMPUTER }; // Alone its panel says that.
                shown(name, Ok(note.into()), Some(rename.into_any_element()))
            }
            Some(Err(why)) => {
                let again = parts::small(parts::normal("again", "Try again"))
                    .on_click(cx.listener(|this, _, _, cx| this.read_name(cx)));
                shown(
                    THIS_COMPUTER,
                    Err(format!("Its name cannot be read. {why}").into()),
                    Some(again.into_any_element()),
                )
            }
        };
        computer(row, assets::IconName::Laptop, true, cx)
    }

    pub(super) fn list(&self, cx: &mut Context<Self>) -> Div {
        let now = now();
        let mut rows = vec![self.here(cx).into_any_element()];
        for (ix, other) in self.team.iter().enumerate() {
            let (busy, failed) = match &self.doing {
                Some(Doing { id, act, failed }) if *id == other.id => {
                    (failed.is_none().then_some(*act), failed.clone())
                }
                _ => (None, None),
            };
            let link = self.shared.backend.link(&other.id);
            let (word, note) = status(other, &link, now);
            let word = match busy {
                Some(Act::Disconnect) => "Disconnecting",
                Some(Act::Reconnect) => "Connecting",
                Some(Act::Remove) => "Removing",
                None => word,
            };
            let reconnect = (link == Link::Disconnected).then(|| {
                let (id, name) = (other.id.clone(), format!("Reconnect {}", other.name));
                parts::small(parts::normal(("reconnect", ix), "Reconnect"))
                    .accessibility_label(name)
                    .loading(busy == Some(Act::Reconnect))
                    .disabled(busy.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| this.act(id.clone(), Act::Reconnect, window, cx)))
            });
            let (asked, apart) = (other.clone(), link.apart());
            let working = matches!(busy, Some(Act::Disconnect | Act::Remove));
            let entries = move |this: &Entity<Self>, _: &mut App| {
                let item = |name: &'static str,
                            icon: assets::IconName,
                            act: fn(&mut Self, &Computer, &mut Window, &mut Context<Self>)| {
                    let (this, asked) = (this.clone(), asked.clone());
                    Item::new(name, icon, move |window, cx| this.update(cx, |this, cx| act(this, &asked, window, cx)))
                };
                let disconnect = (!apart).then(|| {
                    item("Disconnect", assets::IconName::Unplug, |this, asked, window, cx| {
                        this.act(asked.id.clone(), Act::Disconnect, window, cx)
                    })
                });
                let shares = item("Shared projects", assets::IconName::FolderOpen, |this, asked, window, cx| {
                    this.choose_shares(asked, window, cx)
                });
                let remove = Item {
                    loses: true,
                    ..item("Remove", assets::IconName::Trash, |this, asked, window, cx| {
                        this.ask_to_remove(asked, window, cx)
                    })
                };
                [Some(shares), disconnect, Some(remove)].into_iter().flatten().map(Row::Item).collect()
            };
            let button = more(("more", ix), &other.name, cx).loading(working).disabled(busy.is_some());
            let more = Opens::new(("more", ix), "Device", &cx.entity(), entries, button).anchor(Anchor::TopRight);
            let shares = self.shares.get(&other.id);
            // Who closed the question that came by itself finds the way back here.
            let choose =
                shares.is_some_and(|now| now.as_ref().and_then(|now| now.projects()).is_none_or(|ids| ids.is_empty()));
            let choose = (choose && busy.is_none()).then(|| {
                let (asked, name) = (other.clone(), format!("Choose what {} gets", other.name));
                parts::small(parts::normal(("choose", ix), "Choose"))
                    .accessibility_label(name)
                    .on_click(cx.listener(move |this, _, window, cx| this.choose_shares(&asked, window, cx)))
            });
            let state = h_flex()
                .gap(theme::NEAR)
                .children(choose)
                .children(reconnect)
                .child(state(word, &link, cx))
                .child(more);
            let mut note = note.clone();
            for more in [
                shares.map(|shares| gets(shares.as_ref())),
                self.shared.backend.shares_nothing_here(&other.id).then(|| "Shares nothing with you yet".into()),
                self.shared.backend.older(&other.id),
            ]
            .into_iter()
            .flatten()
            {
                note = if note.is_empty() { more } else { format!("{note} · {more}") };
            }
            let note = failed.map_or_else(|| Ok(note.into()), |why| Err(why.into()));
            let id = ElementId::Name(other.id.clone().into());
            rows.push(
                computer(
                    row(id, div().truncate().child(other.name.clone()), note, state, cx),
                    assets::IconName::Monitor,
                    link.online(),
                    cx,
                )
                .into_any_element(),
            );
        }
        if self.team.is_empty() {
            return card("This device", None, rows, None, cx);
        }
        let button = match self.connecting {
            true => parts::normal("connect", "Done"),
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

    pub(super) fn connect(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (label, icon) = match &self.invite {
            Invite::None => ("Make invite", IconName::Plus),
            Invite::Making => ("Making invite", IconName::Plus),
            Invite::Waiting { copied: true, .. } => ("Copied", IconName::Check),
            Invite::Waiting { .. } => ("Copy invite", IconName::Copy),
        };
        let button = parts::starts(parts::normal("invite", label), icon, matches!(self.invite, Invite::Making))
            .track_focus(&self.inviting)
            .w(theme::INVITE)
            .on_click(cx.listener(|this, _, window, cx| this.press_invite(window, cx)));
        let cancel = matches!(self.invite, Invite::Waiting { .. }).then(|| {
            parts::normal("cancel-invite", "Cancel")
                .accessibility_label("Cancel the invite")
                .on_click(cx.listener(|this, _, window, cx| this.cancel_invite(window, cx)))
        });
        let button = h_flex().gap(theme::CLOSE).children(cancel).child(button);
        let (note, shown) = match &self.invite {
            Invite::Waiting { code, made, .. } => {
                let (age, limit) = (made.elapsed().unwrap_or_default(), only_nearby(code));
                let code = div()
                    .px(theme::CLOSE)
                    .py(px(2.))
                    .rounded(theme::SMALL_RADIUS)
                    .bg(theme.muted)
                    .font_family(theme.mono_font_family.clone())
                    .child(beginning(code));
                let left = div()
                    .text_color(theme.muted_foreground)
                    .font_features(theme::numbers())
                    .child(format!("{} · keep AgentMind open", time_left(age).unwrap_or_default()));
                let shown = h_flex()
                    .flex_wrap()
                    .gap_x(theme::NEAR)
                    .gap_y(theme::TIGHT)
                    .text_size(theme::SMALL)
                    .child(code)
                    .child(left);
                let how = match (limit, self.shared.backend.reach()) {
                    // That stays so when the internet is back.
                    (Some(limit), _) => limit,
                    // Sooner it may only not be connected yet.
                    (None, Reach::Nearby) if age > CONNECTED => "Without internet, it only works on this network.",
                    _ => "Paste it on the other device.",
                };
                (self.invite_note.clone().unwrap_or(Ok(format!("{how} {CONNECTING}").into())), Some(shown))
            }
            _ => (self.invite_note.clone().unwrap_or(Ok(CONNECTING.into())), None),
        };
        let invite = v_flex()
            .child(row("invite-note", "Invite a device on another network", note, button, cx))
            .children(shown.map(|shown| shown.pb(theme::NEAR)));

        let empty = self.code.read(cx).value().trim().is_empty();
        let paste = h_flex()
            .gap(theme::CLOSE)
            .child(
                div()
                    .w(theme::FIELD)
                    .flex_shrink_1()
                    .child(Input::new(&self.code).id("code").aria_label("Invite").disabled(self.joining)),
            )
            .child(
                parts::starts(
                    parts::normal("join", if self.joining { "Joining" } else { "Join" }),
                    assets::IconName::LogIn,
                    self.joining,
                )
                .w(theme::JOIN)
                .disabled(empty)
                .on_click(cx.listener(|this, _, window, cx| this.join(window, cx))),
            );
        let note = match self.joining {
            true => Ok("Connecting to the other device.".into()),
            false => self.join_note.clone().unwrap_or(Ok(CONNECTING.into())),
        };
        let join = row("join-note", "Join with an invite", note, paste, cx);
        card(
            "Connect a device",
            None,
            [self.finder.clone().into_any_element(), invite.into_any_element(), join.into_any_element()],
            None,
            cx,
        )
    }
}

pub(super) fn computer(row: Div, icon: assets::IconName, online: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let icon = Icon::new(icon).with_size(theme::ICON).flex_none();
    let icon = icon.text_color(if online { theme.foreground } else { theme.muted_foreground });
    h_flex().gap(theme::NEAR).child(icon).child(row.flex_1().min_w_0())
}

pub(super) fn state(word: &'static str, link: &Link, cx: &App) -> Div {
    let tone = match link {
        _ if matches!(word, "Connecting" | "Disconnecting" | "Removing") => Tone::Busy,
        _ if link.online() => Tone::Good,
        // Only a new invite helps.
        Link::Removed => Tone::You,
        _ => Tone::Calm,
    };
    parts::badge(tone, word, cx)
}

pub(super) fn more(id: impl Into<ElementId>, name: &str, cx: &App) -> Button {
    let icon = Icon::new(IconName::Ellipsis).text_color(cx.theme().muted_foreground);
    parts::icon(id, icon, "More").accessibility_label(format!("More for {name}"))
}

pub(super) fn drawing(cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    let device = |icon: assets::IconName| Icon::new(icon).with_size(theme::DRAWING);
    let between = Icon::new(IconName::Ellipsis).with_size(theme::ICON).text_color(quiet);
    h_flex()
        .gap(theme::TIGHT)
        .child(device(assets::IconName::Laptop))
        .child(between)
        .child(device(assets::IconName::Monitor))
}

impl Render for Computers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let alone = self.team.is_empty();
        let connect = (alone || self.connecting).then(|| self.connect(cx));
        let cards = v_flex().gap(theme::NEAR);
        let cards = if alone {
            cards.children(connect).child(self.list(cx))
        } else {
            cards.child(self.list(cx)).children(connect)
        };
        v_flex().w_full().child(heading(Page::Computers)).child(cards)
    }
}
