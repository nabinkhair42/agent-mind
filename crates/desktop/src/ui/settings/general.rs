use super::super::menu::{CheckForUpdates, ShowUpdates, ToggleStatusBar};
use super::super::popup::{Item, Opens, Row};
use super::super::updates::State;
use super::super::{EnterJoins, Shared, parts, updates};
use super::{Page, Settings, card, choice, heading, line, row};
use crate::theme;
use agentmind_desktop::layout::{Accent, Look, Tell};
use agentmind_desktop::settings::closing_quits;
use gpui_kit::component::button::{Button, Toggle, ToggleGroup};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use std::rc::Rc;

const ACCENT: &str = "Accent color";
const STATUS_BAR: &str = "Status bar";
const AWAKE: &str = "Keep this device awake";
const PUT_AWAY: &str = "Put finished and gone sessions away";
const AFTER_RESET: &str = "Continue after a limit resets";
const ENTER: &str = "While the agent works, Enter";
const TELL_RUNS: &str = "Send the result of Run to the agent";
const FINISHED: &str = "Finished turns";
const NEEDS_YOU: &str = "Needs you";
const ICON_NUMBER: &str = "Number on the app icon";
/// Only some docks of Linux take a number.
const ICON_NOTE: &str = if cfg!(target_os = "linux") {
    "Sessions that need you and finished ones that you have not looked at. Only docks such as Ubuntu's and KDE's show it."
} else {
    "Sessions that need you and finished ones that you have not looked at."
};
const BY_ITSELF: &str = "Update automatically";
const AT_ONCE: &str = "Sessions that one session starts, working at once";

pub fn page(shared: &Shared, page: &Entity<Settings>, cx: &App) -> Div {
    let cards = v_flex()
        .gap(theme::NEAR)
        .child(window(shared.clone(), cx))
        .child(sessions(shared.clone(), page, cx))
        .child(notifications(shared.clone(), page, cx))
        .child(versions(shared.clone(), cx));
    v_flex().child(heading(Page::General)).child(cards)
}

fn window(shared: Shared, cx: &App) -> Div {
    let (now, accent, bar) = (shared.layout.get().look, shared.layout.get().accent, shared.layout.get().status_bar);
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
    // The shell puts what it knows into the bar when it comes.
    let bar = Switch::new("status-bar")
        .accessibility_label(STATUS_BAR)
        .checked(bar)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleStatusBar), cx));
    let bar = line(STATUS_BAR, div(), bar);
    let closing = closing_quits().then(|| {
        let note = "Quits AgentMind, because this desktop has no tray. Follow-ups wait until you open it again.";
        row("closing-note", "Closing the window", Ok(note.into()), div(), cx)
    });
    card("Window", None, [look, accent, bar].into_iter().chain(closing).map(IntoElement::into_any_element), None, cx)
}

fn sessions(shared: Shared, page: &Entity<Settings>, cx: &App) -> Div {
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
    let after = row("after-reset-note", AFTER_RESET, Ok("This uses your credit.".into()), switch, cx);
    let kept = shared.clone();
    let ways = [("Queue", false), ("Send now", true)];
    let ways = ToggleGroup::new("enter")
        .accessibility_label(ENTER)
        .children(ways.map(|(name, joins)| Toggle::new(name).label(name).checked(joins == now.enter_joins)))
        .on_click(move |chosen, window, cx| {
            if let Some(ix) = chosen.iter().position(|chosen| *chosen) {
                kept.keep_layout(|layout| layout.enter_joins = ix == 1, cx);
                cx.set_global(EnterJoins(ix == 1));
                window.refresh();
            }
        });
    let enter = line(ENTER, div(), choice(ways, cx));
    let kept = shared.clone();
    let switch = Switch::new("tell-runs").accessibility_label(TELL_RUNS).checked(now.tell_runs).on_click(
        move |on, window, cx| {
            kept.keep_layout(|layout| layout.tell_runs = *on, cx);
            window.refresh();
        },
    );
    let runs = line(TELL_RUNS, div(), switch);
    let at_once = at_once(shared.clone(), page);
    let put_away = put_away(shared.clone(), cx);
    let switch = Switch::new("awake").accessibility_label(AWAKE).checked(now.awake).on_click(move |on, window, cx| {
        shared.keep_layout(|layout| layout.awake = *on, cx);
        shared.backend.stay_awake(*on);
        window.refresh();
    });
    let awake =
        row("awake-note", AWAKE, Ok("Only while an agent works, and not with the lid closed.".into()), switch, cx);
    let all = [enter, after, runs, at_once, awake, put_away];
    card("Sessions", None, all.map(IntoElement::into_any_element), None, cx)
}

/// It counts in the graph, so also without a window.
fn put_away(shared: Shared, cx: &App) -> Div {
    let on = shared.layout.get().put_away;
    let switch = Switch::new("put-away").accessibility_label(PUT_AWAY).checked(on).on_click(move |on, window, cx| {
        let on = *on;
        shared.keep_layout(|layout| layout.put_away = on, cx);
        let backend = shared.backend.clone();
        cx.background_spawn(async move { backend.put_finished_away(on) }).detach();
        window.refresh();
    });
    let note = "A session that another one began goes to the archive ten minutes after its work is done, unless you wrote in it or its work is not joined yet. So does every session whose folder is gone for ten minutes. A pinned one, one with a draft and the one in front stay.";
    row("put-away-note", PUT_AWAY, Ok(note.into()), switch, cx)
}

/// It counts in the graph, which `agentmind start` reads without a window.
fn at_once(shared: Shared, page: &Entity<Settings>) -> Div {
    let now = shared.layout.get().at_once;
    let kept = shared.clone();
    let rows = move |_: &Entity<Settings>, _: &mut App| {
        let row = |most: u8| {
            let shared = kept.clone();
            let take = move |window: &mut Window, cx: &mut App| {
                shared.keep_layout(|layout| layout.at_once = most, cx);
                let backend = shared.backend.clone();
                cx.background_spawn(async move { backend.start_at_once(most) }).detach();
                window.refresh();
            };
            let now = kept.layout.get().at_once == most;
            Row::Item(Item { name: most.to_string().into(), now, take: Some(Rc::new(take)), ..Item::default() })
        };
        (1..=agentmind_engine::AT_ONCE.1).map(row).collect()
    };
    let button = parts::small(parts::normal("at-once", now.to_string()))
        .dropdown_caret(true)
        .accessibility_label(format!("{AT_ONCE}: {now}"));
    line(AT_ONCE, div(), Opens::new("at-once", AT_ONCE, page, rows, button).anchor(Anchor::TopRight))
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
    let finished = line(FINISHED, div(), menu);
    let kept = shared.clone();
    let switch = Switch::new("needs-you").accessibility_label(NEEDS_YOU).checked(now.tell_needs).on_click(
        move |on, window, cx| {
            kept.keep_layout(|layout| layout.tell_needs = *on, cx);
            window.refresh();
        },
    );
    let needs = line(NEEDS_YOU, div(), switch);
    let switch = Switch::new("icon-number").accessibility_label(ICON_NUMBER).checked(now.icon_number).on_click(
        move |on, window, cx| {
            shared.keep_layout(|layout| layout.icon_number = *on, cx);
            shared.show_badge(cx);
            window.refresh();
        },
    );
    let number = row("icon-number-note", ICON_NUMBER, Ok(ICON_NOTE.into()), switch, cx);
    card("Notifications", None, [finished, needs, number].map(IntoElement::into_any_element), None, cx)
}

fn versions(shared: Shared, cx: &App) -> Div {
    let now = shared.updates.read(cx);
    let see = |button: Button| {
        parts::small(button).on_click(|_, window, cx| window.dispatch_action(Box::new(ShowUpdates), cx))
    };
    let news = match now.out() {
        Some(_) => see(parts::main("update", "Show update")),
        None => see(parts::quiet("news", "What is new")),
    };
    // Nothing looks by itself and nothing was said yet.
    let off = now.can_look() && !shared.layout.get().updates && matches!(now.state, State::Unknown);
    let look = (now.can_look() && now.out().is_none()).then(|| {
        let button = parts::small(parts::normal("look", if off { "Check now" } else { "Check for updates" }));
        parts::starts(button, assets::IconName::CircleArrowDown, matches!(now.state, State::Checking))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CheckForUpdates), cx))
    });
    let note = match now.words() {
        _ if off => Ok("Updates are off. AgentMind does not look for new versions.".into()),
        words => words.map(Into::into).map_err(Into::into),
    };
    let buttons = h_flex().flex_none().gap(theme::CLOSE).child(news).children(look);
    // As high without the line below the name, which comes and goes.
    let version = row("version-note", updates::name(), note, buttons, cx).min_h(theme::SETTING_ROW + theme::CLOSE);
    let by_itself = now.can_look().then(|| {
        let on = shared.layout.get().updates;
        let switch =
            Switch::new("updates").accessibility_label(BY_ITSELF).checked(on).on_click(move |on, window, cx| {
                shared.keep_layout(|layout| layout.updates = *on, cx);
                window.refresh();
            });
        line(BY_ITSELF, div(), switch)
    });
    card("AgentMind", None, std::iter::once(version).chain(by_itself).map(IntoElement::into_any_element), None, cx)
}
