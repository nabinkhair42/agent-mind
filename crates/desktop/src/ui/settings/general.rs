use super::super::menu::{CheckForUpdates, ShowUpdates};
use super::super::popup::{Item, Opens, Row};
use super::super::updates::State;
use super::super::{EnterJoins, Shared, parts, updates};
use super::{Page, Settings, card, choice, heading, line, row};
use crate::theme;
use agentmind_desktop::layout::Tell;
use agentmind_desktop::settings::closing_quits;
use gpui_kit::component::button::{Button, Toggle, ToggleGroup};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use std::rc::Rc;

const AWAKE: &str = "Keep this device awake";
const PUT_AWAY: &str = "Archive finished sessions";
const AFTER_RESET: &str = "Continue after a limit resets";
const ENTER: &str = "While the agent works, Enter";
const TELL_RUNS: &str = "Tell the agent what Run printed";
const FINISHED: &str = "Finished turns";
const NEEDS_YOU: &str = "Needs you";
const ICON_NUMBER: &str = "Number on the app icon";
/// Only some docks of Linux take a number.
const ICON_NOTE: &str =
    if cfg!(target_os = "linux") { "Not every dock shows it." } else { "Sessions that need you or finished." };
const OFF_IN_SYSTEM: &str = "Off in the system's settings.";
/// The page of Apple for notifications. It has no address for one app, so the person picks AgentMind in the list.
const SYSTEM_NOTIFICATIONS: &str = "x-apple.systempreferences:com.apple.Notifications-Settings.extension";
const AT_ONCE: &str = "Sessions one session may run at once";

pub fn page(shared: &Shared, page: &Entity<Settings>, cx: &App) -> Div {
    let cards = v_flex()
        .gap(theme::NEAR)
        .child(notifications(shared.clone(), page, cx))
        .child(working(shared.clone(), page, cx))
        .child(by_itself(shared.clone(), cx))
        .child(versions(shared.clone(), cx));
    v_flex().child(heading(Page::General)).child(cards)
}

fn working(shared: Shared, page: &Entity<Settings>, cx: &App) -> Div {
    let now = shared.layout.get();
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
    let all = [enter, runs, at_once(shared, page)];
    card("While you work", None, all.map(IntoElement::into_any_element), None, cx)
}

fn by_itself(shared: Shared, cx: &App) -> Div {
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
    let after = row("after-reset-note", AFTER_RESET, Ok("Uses your credit.".into()), switch, cx);
    let put_away = put_away(shared.clone(), cx);
    let switch = Switch::new("awake").accessibility_label(AWAKE).checked(now.awake).on_click(move |on, window, cx| {
        shared.keep_layout(|layout| layout.awake = *on, cx);
        shared.backend.stay_awake(*on);
        window.refresh();
    });
    let awake = row("awake-note", AWAKE, Ok("Only while an agent works.".into()), switch, cx);
    let closing =
        closing_quits().then(|| row("closing-note", "Closing the window", Ok("Quits AgentMind.".into()), div(), cx));
    let all = [after, awake, put_away].into_iter().chain(closing);
    card("By itself", None, all.map(IntoElement::into_any_element), None, cx)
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
    let note = "Only those that another session started, and those whose folder is gone.";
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
    // Read in the background, so the line comes with the next drawing.
    super::super::badge::look_at_right();
    let (note, control) = if super::super::badge::off_in_system() {
        let open = parts::small(parts::normal("icon-number-system", "Open System Settings"))
            .on_click(|_, _, cx| cx.open_url(SYSTEM_NOTIFICATIONS));
        (OFF_IN_SYSTEM, h_flex().gap(theme::CLOSE).child(open).child(switch).into_any_element())
    } else {
        (ICON_NOTE, switch.into_any_element())
    };
    let number = row("icon-number-note", ICON_NUMBER, Ok(note.into()), control, cx);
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
    let look = (now.can_look() && now.out().is_none()).then(|| {
        let button = parts::small(parts::normal("look", "Check for updates"));
        parts::starts(button, assets::IconName::CircleArrowDown, matches!(now.state, State::Checking))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CheckForUpdates), cx))
    });
    let note = now.words().map(Into::into).map_err(Into::into);
    let buttons = h_flex().flex_none().gap(theme::CLOSE).child(news).children(look);
    // As high without the line below the name, which comes and goes.
    let version = row("version-note", updates::name(), note, buttons, cx).min_h(theme::SETTING_ROW + theme::CLOSE);
    card("AgentMind", None, [version].map(IntoElement::into_any_element), None, cx)
}
