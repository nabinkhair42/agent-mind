//! The look, what closing the window does, and new versions.

use super::super::updates::State;
use super::super::{RestartToUpdate, Shared, updates};
use super::{Page, card, heading, quiet_button, row};
use crate::theme;
use agentmind_desktop::layout::Look;
use agentmind_desktop::settings::CLOSING;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleGroup};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, v_flex};
use gpui_kit::*;

pub fn page(shared: &Shared, cx: &App) -> Div {
    let cards = v_flex().gap(theme::NEAR).child(window(shared.clone(), cx)).child(versions(shared.clone(), cx));
    v_flex().child(heading(Page::General, cx)).child(cards)
}

fn window(shared: Shared, cx: &App) -> Div {
    let now = shared.layout.get().look;
    let looks = ToggleGroup::new("look")
        .single()
        .accessibility_label("Look")
        .gap(px(2.))
        .children(Look::ALL.map(|(name, look)| Toggle::new(name).label(name).checked(look == now)))
        // A click on the present look would leave none chosen.
        .on_click(move |chosen, window, cx| {
            if let Some(ix) = chosen.iter().position(|chosen| *chosen) {
                shared.look(Look::ALL[ix].1, window, cx);
            }
        });
    // Its own ground, so that the looks which are not chosen are buttons too.
    let looks = div().p(px(2.)).rounded(theme::RADIUS).bg(cx.theme().muted).child(looks);
    let look = row("look-note", "Look", Ok("System follows this computer.".into()), looks, cx);
    let closing = row("closing-note", "Closing the window", Ok(CLOSING.into()), div(), cx);
    card("Window", None, [look.into_any_element(), closing.into_any_element()], None, cx)
}

fn versions(shared: Shared, cx: &App) -> Div {
    let all = shared.updates.clone();
    let now = all.read(cx);
    let look = |name| {
        let all = all.clone();
        quiet_button("look-for-updates", name, cx).small().on_click(move |_, _, cx| all.update(cx, |all, cx| all.look(false, cx)))
    };
    let button = match &now.state {
        _ if now.waiting().is_some() => {
            Some(Button::new("restart").primary().small().label("Restart to update").on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx)))
        }
        _ if !now.can_look() => None,
        State::Checking => Some(look("Check for updates").loading(true).disabled(true)),
        State::Loading(..) => Some(look("Update").loading(true).disabled(true)),
        State::Found(new) if !new.by_hand() => {
            let (all, new) = (all.clone(), new.clone());
            Some(Button::new("update").primary().small().label("Update").on_click(move |_, _, cx| all.update(cx, |all, cx| all.load(new.clone(), cx))))
        }
        _ => Some(look("Check for updates")),
    };
    let note = now.words().map(Into::into).map_err(Into::into);
    let version = row("version-note", updates::name(), note, div().children(button), cx);
    let by_itself = now.can_look().then(|| {
        let on = shared.layout.get().updates;
        let switch = Switch::new("updates").accessibility_label("Look for new versions").checked(on).on_click(move |on, window, cx| {
            shared.keep_layout(|layout| layout.updates = *on, cx);
            window.refresh();
        });
        row("updates-note", "Look for new versions", Ok("AgentMind gets them in the background, and installs them when it starts again.".into()), switch, cx)
    });
    card("AgentMind", None, std::iter::once(version).chain(by_itself).map(IntoElement::into_any_element), None, cx)
}

