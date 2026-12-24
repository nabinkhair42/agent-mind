//! The look, and what closing the window does.

use super::super::Shared;
use super::{Page, card, heading, row};
use crate::theme;
use agentmind_desktop::layout::Look;
use agentmind_desktop::settings::CLOSING;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;

pub fn page(shared: &Shared, cx: &App) -> Div {
    let (shared, now) = (shared.clone(), shared.layout.get().look);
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
    v_flex().child(heading(Page::General, None)).child(card("Window", None, [look.into_any_element(), closing.into_any_element()], None, cx))
}
