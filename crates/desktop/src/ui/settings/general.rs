//! The look, what closing the window does, what sessions may do on their own, and new versions.

use super::super::updates::State;
use super::super::{RestartToUpdate, Shared, parts, updates};
use super::{Page, card, choice, heading, line, row};
use crate::theme;
use agentmind_desktop::layout::Look;
use agentmind_desktop::settings::CLOSING;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::v_flex;
use gpui_kit::*;
use std::time::{SystemTime, UNIX_EPOCH};

const AWAKE: &str = "Keep this device awake";
const AFTER_RESET: &str = "Continue after a limit resets";

pub fn page(shared: &Shared, cx: &App) -> Div {
    let cards = v_flex()
        .gap(theme::NEAR)
        .child(window(shared.clone(), cx))
        .child(sessions(shared.clone(), cx))
        .child(versions(shared.clone(), cx));
    v_flex().child(heading(Page::General, cx)).child(cards)
}

fn window(shared: Shared, cx: &App) -> Div {
    let now = shared.layout.get().look;
    let looks = ToggleGroup::new("look")
        .accessibility_label("Look")
        .children(Look::ALL.map(|(name, look)| Toggle::new(name).label(name).checked(look == now)))
        // A click on the present look would leave none chosen.
        .on_click(move |chosen, window, cx| {
            if let Some(ix) = chosen.iter().position(|chosen| *chosen) {
                shared.look(Look::ALL[ix].1, window, cx);
            }
        });
    let look = line("Look", div(), choice(looks, cx));
    // On a Mac it does what every Mac app does.
    let closing =
        (!cfg!(target_os = "macos")).then(|| row("closing-note", "Closing the window", Ok(CLOSING.into()), div(), cx));
    card("Window", None, std::iter::once(look).chain(closing).map(IntoElement::into_any_element), None, cx)
}

fn sessions(shared: Shared, cx: &App) -> Div {
    let now = shared.layout.get();
    let kept = shared.clone();
    let switch = Switch::new("after-reset")
        .accessibility_label(AFTER_RESET)
        .checked(now.after_reset.is_some())
        .on_click(move |on, window, cx| {
            let since = on.then(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs() as i64));
            kept.keep_layout(|layout| layout.after_reset = since, cx);
            kept.backend.go_on_after_reset(since);
            window.refresh();
        });
    let after = row(
        "after-reset-note",
        AFTER_RESET,
        Ok("Sessions that ran out of credit go on by themselves. This uses your credit.".into()),
        switch,
        cx,
    );
    let switch = Switch::new("awake").accessibility_label(AWAKE).checked(now.awake).on_click(move |on, window, cx| {
        shared.keep_layout(|layout| layout.awake = *on, cx);
        shared.backend.stay_awake(*on);
        window.refresh();
    });
    let awake = row(
        "awake-note",
        AWAKE,
        Ok("Only while an agent works or is about to continue. Closing the lid still puts it to sleep.".into()),
        switch,
        cx,
    );
    card("Sessions", None, [after, awake].map(IntoElement::into_any_element), None, cx)
}

fn versions(shared: Shared, cx: &App) -> Div {
    let all = shared.updates.clone();
    let now = all.read(cx);
    // Without a newer version there is nothing to press. It looks for one by itself, and from the menu.
    let button = match &now.state {
        _ if now.waiting().is_some() => Some(
            parts::small(parts::main("restart", "Restart to update"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx)),
        ),
        State::Loading(..) => Some(parts::starts(
            parts::small(parts::normal("loading", "Update")),
            assets::IconName::CircleArrowDown,
            true,
        )),
        State::Failed(_) if now.can_look() => {
            let all = all.clone();
            Some(
                parts::small(parts::normal("look-again", "Try again"))
                    .on_click(move |_, _, cx| all.update(cx, |all, cx| all.look(false, cx))),
            )
        }
        State::Found(new) if !new.by_hand() => {
            let (all, new) = (all.clone(), new.clone());
            Some(
                parts::small(parts::main("update", "Update"))
                    .on_click(move |_, _, cx| all.update(cx, |all, cx| all.load(new.clone(), cx))),
            )
        }
        _ => None,
    };
    let note = now.words().map(Into::into).map_err(Into::into);
    let version = row("version-note", updates::name(), note, div().children(button), cx);
    let by_itself = now.can_look().then(|| {
        let on = shared.layout.get().updates;
        let switch = Switch::new("updates").accessibility_label("Look for new versions").checked(on).on_click(
            move |on, window, cx| {
                shared.keep_layout(|layout| layout.updates = *on, cx);
                window.refresh();
            },
        );
        row(
            "updates-note",
            "Look for new versions",
            Ok("AgentMind gets them in the background, and installs them when it starts again.".into()),
            switch,
            cx,
        )
    });
    card("AgentMind", None, std::iter::once(version).chain(by_itself).map(IntoElement::into_any_element), None, cx)
}
