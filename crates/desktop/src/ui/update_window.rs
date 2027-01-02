//! What is new in a version, and the one next step to it. It opens after a click, and once by itself after an update.

use super::links::Rich;
use super::menu::RestartToUpdate;
use super::parts::{self, Content};
use super::transcript::{Transcript, prose};
use super::updates::{State, Updates, VERSION};
use super::{Shared, icons, secret};
use crate::theme;
use agentmind_desktop::settings::room;
use agentmind_desktop::update::{ProviderState, ProviderUpdate, RELEASES, news, notes};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

pub struct UpdateWindow {
    updates: Entity<Updates>,
    /// It tells what came with the version that runs, whatever else is out.
    after: bool,
    transcript: Entity<Transcript>,
    rich: Rich,
    focus: FocusHandle,
}

impl UpdateWindow {
    /// What it returns is gone once the window is closed.
    pub fn open(shared: &Shared, after: bool, window: &mut Window, cx: &mut App) -> WeakEntity<Self> {
        let rich = Rich::new(cx);
        let transcript = cx.new(|cx| Transcript::new(shared.clone(), rich.clone(), ListAlignment::Top, cx));
        let updates = shared.updates.clone();
        if !after {
            let seen = updates.update(cx, |updates, cx| updates.looked(cx));
            shared.kept().seen = seen;
            shared.save_kept(cx);
        }
        let view = cx.new(|cx| Self { updates, after, transcript, rich, focus: cx.focus_handle() });
        let (this, focus, scroll) = (view.downgrade(), view.read(cx).focus.clone(), ScrollHandle::new());
        window.open_dialog(cx, move |dialog, window, cx| view.read(cx).draw(dialog, &scroll, window, cx));
        // Not on a button: it can come by itself while the person presses a key.
        focus.focus(window, cx);
        this
    }

    fn draw(&self, dialog: Dialog, scroll: &ScrollHandle, window: &Window, cx: &App) -> Dialog {
        let all = self.updates.read(cx);
        let out = all.out().filter(|_| !self.after);
        // Only the providers have something new.
        let only = out.is_none() && !self.after && !all.providers.is_empty();
        let title = match out {
            _ if only => "Updates".into(),
            Some(version) => format!("What is new in AgentMind {version}"),
            None => format!("What is new in AgentMind {VERSION}"),
        };
        let size = all.found().and_then(|new| new.size()).filter(|_| all.waiting().is_none());
        let size = size.map(|size| format!(" The download has {}.", room(size))).unwrap_or_default();
        let about = out.filter(|_| !only).map(|_| format!("You have {VERSION}.{size}")).unwrap_or_default();
        let words = match out {
            Some(_) => all.found().map_or("", |new| &new.notes),
            None => notes(),
        };
        let words = if only {
            div()
        } else if words.is_empty() {
            let page = news(out.unwrap_or(VERSION));
            let button = parts::small(parts::normal("page", "Open the page"));
            v_flex()
                .items_start()
                .gap(theme::NEAR)
                .child("What is new stands on the page of this version.")
                .child(button.on_click(move |_, _, cx| cx.open_url(&page)))
        } else {
            div().child(self.text(words, cx))
        };
        let said = if self.after { Ok(String::new()) } else { all.words() };
        let (role, color) = match &said {
            Ok(_) => (Role::Status, cx.theme().muted_foreground),
            Err(_) => (Role::Alert, theme::danger(cx.theme())),
        };
        let said = Some(said.unwrap_or_else(|why| why)).filter(|said| !said.is_empty());
        let said = said.map(|said| div().id("update-state").role(role).text_color(color).child(said).test_support());
        let body = v_flex()
            .track_focus(&self.focus)
            .gap(theme::APART)
            .text_size(theme::BODY)
            .line_height(relative(theme::READING_LINES))
            // First, because the news can be longer than the window.
            .children(said)
            .child(words)
            .children(providers(&all.providers, cx));
        let no = parts::normal("later", if out.is_some() || only { "Later" } else { "Close" });
        let no = no.on_click(|_, window, cx| window.close_dialog(cx));
        let next = self.next(cx).filter(|_| !self.after && !only);
        let content = Content {
            title: title.into(),
            about: about.into(),
            wide: theme::QUESTION,
            scroll: scroll.clone(),
            body: body.into_any_element(),
            buttons: std::iter::once(no).chain(next).collect(),
        };
        content.on(dialog, window, cx)
    }

    /// The words of a version that is out come from the network: they are shown, and only a click on a link to https goes
    /// anywhere.
    fn text(&self, notes: &str, cx: &App) -> TextView {
        let body = SharedString::from(secret::markdown(notes));
        let text = TextView::markdown("news", body.clone());
        prose(text, (&body, None), &self.transcript, &self.rich, None, cx)
            .link(|link, _| is_safe(&link.url).then(|| link.clone()))
            .on_link_hover(|_, _, _| {})
            .on_link_click(|url, event, _, cx| {
                if is_safe(url) && !event.is_right_click() {
                    cx.open_url(url);
                }
            })
    }

    /// The one next step.
    fn next(&self, cx: &App) -> Option<Button> {
        let (all, arrow) = (self.updates.read(cx), IconName::CircleArrowDown);
        let load = |button: Button| {
            let updates = self.updates.clone();
            let new = all.found().cloned();
            button.on_click(move |_, _, cx| {
                new.iter().for_each(|new| updates.update(cx, |all, cx| all.load(new.clone(), cx)))
            })
        };
        let look = |button: Button| {
            let updates = self.updates.clone();
            button.on_click(move |_, _, cx| updates.update(cx, |all, cx| all.look(false, cx)))
        };
        Some(match &all.state {
            _ if all.waiting().is_some() => parts::main("restart", "Restart to update")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx)),
            _ if !all.can_look() => return None,
            State::Loading(_, percent) => {
                parts::starts(parts::normal("loading", format!("{percent}%")).min_w(theme::PERCENT), arrow, true)
            }
            State::Checking => parts::starts(parts::normal("checking", "Check for updates"), arrow, true),
            State::Found(new) if new.by_hand() => {
                parts::main("download", "Download").on_click(|_, _, cx| cx.open_url(RELEASES))
            }
            State::Found(_) => load(parts::main("update", "Update")),
            State::Failed(Some(_), _) => load(parts::normal("load-again", "Try again")),
            State::Failed(None, _) => look(parts::normal("look-again", "Try again")),
            _ => parts::starts(look(parts::normal("look", "Check for updates")), arrow, false),
        })
    }
}

/// Below AgentMind, because the providers update themselves and need no restart of it.
fn providers(all: &[ProviderUpdate], cx: &App) -> Option<Div> {
    let quiet = cx.theme().muted_foreground;
    let row = |(ix, provider): (usize, &ProviderUpdate)| {
        let (name, click) = (provider.agent.title(), provider.update.clone());
        let button = parts::small(parts::normal(("provider-update", ix), "Update"));
        let button = parts::starts(button, IconName::CircleArrowDown, provider.state == ProviderState::Updating)
            .accessibility_label(format!("Update {name}"))
            .disabled(matches!(provider.state, ProviderState::Waits(_)))
            .on_click(move |_, _, cx| click(cx));
        let (line, color) = match &provider.state {
            ProviderState::Failed(why) => (why.clone(), theme::danger(cx.theme())),
            ProviderState::Waits(until) => (until.clone(), quiet),
            _ => (format!("{}, {} is there", provider.from, provider.to), quiet),
        };
        let words = v_flex().flex_1().min_w_0().child(name).child(div().text_color(color).child(line));
        h_flex().gap(theme::CLOSE).child(icons::mark(Some(provider.agent), cx)).child(words).child(button)
    };
    let rows = all.iter().enumerate().map(row);
    (!all.is_empty())
        .then(|| v_flex().gap(theme::NEAR).child(div().text_color(quiet).child("Providers")).children(rows))
}

fn is_safe(url: &str) -> bool {
    url.starts_with("https://")
}
