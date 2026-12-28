use super::super::popup::{Item, Opens, Row};
use super::super::updates::State;
use super::super::{RestartToUpdate, Shared, parts, updates};
use super::{Page, Settings, card, choice, heading, line, row};
use crate::theme;
use agentmind_desktop::layout::{Accent, Look, Tell};
use agentmind_desktop::settings::closing;
use agentmind_desktop::update::RELEASES;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;
use std::rc::Rc;

const ACCENT: &str = "Accent color";
const AWAKE: &str = "Keep this device awake";
const AFTER_RESET: &str = "Continue after a limit resets";
const TELL_RUNS: &str = "Send the result of Run to the agent";
const FINISHED: &str = "Finished turns";
const NEEDS_YOU: &str = "Needs you";

pub fn page(shared: &Shared, page: &Entity<Settings>, cx: &App) -> Div {
    let cards = v_flex()
        .gap(theme::NEAR)
        .child(window(shared.clone(), cx))
        .child(sessions(shared.clone(), cx))
        .child(notifications(shared.clone(), page, cx))
        .child(versions(shared.clone(), cx));
    v_flex().child(heading(Page::General, cx)).child(cards)
}

fn window(shared: Shared, cx: &App) -> Div {
    let (now, accent) = (shared.layout.get().look, shared.layout.get().accent);
    let kept = shared.clone();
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
    let color = |(name, one)| {
        let color = theme::swatch(one, cx.theme());
        Toggle::new(name)
            .tooltip(name)
            .checked(one == accent)
            .child(div().size(theme::SMALL_ICON).rounded_full().bg(color))
    };
    let accents = ToggleGroup::new("accent").accessibility_label(ACCENT).children(Accent::ALL.map(color)).on_click(
        move |chosen, window, cx| {
            if let Some(ix) = chosen.iter().position(|chosen| *chosen) {
                kept.accent(Accent::ALL[ix].1, window, cx);
            }
        },
    );
    let accent = line(ACCENT, div(), choice(accents, cx));
    // On a Mac it does what every Mac app does.
    let closing = (!cfg!(target_os = "macos"))
        .then(|| row("closing-note", "Closing the window", Ok(closing().into()), div(), cx));
    card("Window", None, [look, accent].into_iter().chain(closing).map(IntoElement::into_any_element), None, cx)
}

fn sessions(shared: Shared, cx: &App) -> Div {
    let now = shared.layout.get();
    let kept = shared.clone();
    let switch = Switch::new("after-reset")
        .accessibility_label(AFTER_RESET)
        .checked(now.after_reset.is_some())
        .on_click(move |on, window, cx| {
            let since = on.then(crate::ui::now);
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
    let kept = shared.clone();
    let switch = Switch::new("tell-runs").accessibility_label(TELL_RUNS).checked(now.tell_runs).on_click(
        move |on, window, cx| {
            kept.keep_layout(|layout| layout.tell_runs = *on, cx);
            window.refresh();
        },
    );
    let runs = row(
        "tell-runs-note",
        TELL_RUNS,
        Ok("When a command that you run from an answer has ended, the agent gets its output and goes on.".into()),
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
    card("Sessions", None, [after, runs, awake].map(IntoElement::into_any_element), None, cx)
}

fn notifications(shared: Shared, page: &Entity<Settings>, cx: &App) -> Div {
    let now = shared.layout.get();
    let kept = shared.clone();
    let rows = move |_: &Entity<Settings>, _: &mut App| {
        let row = |(name, tell): (&'static str, Tell)| {
            let shared = kept.clone();
            let take = move |window: &mut Window, cx: &mut App| {
                shared.keep_layout(|layout| layout.tell_finished = tell, cx);
                window.refresh();
            };
            let now = kept.layout.get().tell_finished == tell;
            Row::Item(Item { name: name.into(), now, take: Some(Rc::new(take)), ..Item::default() })
        };
        Tell::ALL.map(row).into()
    };
    let name = now.tell_finished.name();
    let button = parts::small(parts::normal("finished-turns", name))
        .dropdown_caret(true)
        .accessibility_label(format!("{FINISHED}: {name}"));
    let menu = Opens::new("finished-turns", FINISHED, page, rows, button).anchor(Anchor::TopRight);
    let finished = row("finished-note", FINISHED, Ok("Also when one stops with an error or a limit.".into()), menu, cx);
    let switch = Switch::new("needs-you").accessibility_label(NEEDS_YOU).checked(now.tell_needs).on_click(
        move |on, window, cx| {
            shared.keep_layout(|layout| layout.tell_needs = *on, cx);
            window.refresh();
        },
    );
    let needs = row(
        "needs-you-note",
        NEEDS_YOU,
        Ok("When a session waits for you while you are in another app.".into()),
        switch,
        cx,
    );
    card("Notifications", None, [finished, needs].map(IntoElement::into_any_element), None, cx)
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
        State::Found(new) if new.by_hand() => {
            Some(parts::small(parts::normal("download", "Download")).on_click(|_, _, cx| cx.open_url(RELEASES)))
        }
        State::Found(new) => {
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
