//! The list of things an agent has to do, with what is over and what it works on.

use crate::theme;
use crate::ui::{icons, secret};
use agentmind_desktop::app::shown_path;
use agentmind_desktop::live::{Todo, todo::State};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::ops::Range;

/// How many stand there. Of a longer list, those around the first one that is not over.
const MOST: usize = 8;

fn shown(all: &[Todo]) -> Range<usize> {
    let first = all.iter().position(|todo| todo.state != State::Done).unwrap_or(all.len());
    let from = first.saturating_sub(1).min(all.len().saturating_sub(MOST));
    from..all.len().min(from + MOST)
}

pub fn card(id: impl Into<ElementId>, all: &[Todo], cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let done = all.iter().filter(|todo| todo.state == State::Done).count();
    let count = format!("{done} of {} done", all.len());
    let shown = shown(all);
    let line = |ix: usize| {
        let (text, state) = (shown_path(&all[ix].text), all[ix].state);
        let (icon, color, says) = match state {
            State::Done => (Icon::new(IconName::CircleCheck).with_size(theme::SMALL_ICON).text_color(theme.muted_foreground).into_any_element(), theme.muted_foreground, "Done"),
            State::Now => (icons::runs(cx).into_any_element(), theme.foreground, "Now"),
            State::Open => (Icon::new(assets::IconName::CircleDashed).with_size(theme::SMALL_ICON).text_color(theme.muted_foreground).into_any_element(), theme.muted_foreground, "Open"),
        };
        let words = div().flex_1().min_w_0().text_color(color).child(secret::whole("to-do", &text, cx));
        h_flex().id(ix).role(Role::ListItem).aria_label(format!("{says}: {text}")).w_full().items_start().gap(theme::CLOSE).child(h_flex().h_6().flex_none().child(icon)).child(words.line_height(rems(1.5)))
    };
    let rest = all.len() - shown.end;
    v_flex()
        .id(id)
        .role(Role::List)
        .aria_label(format!("To do, {count}"))
        .w_full()
        .gap(theme::TIGHT)
        .px(theme::NEAR)
        .py(theme::CLOSE)
        .rounded(theme::SURFACE_RADIUS)
        .border_1()
        .border_color(theme.border)
        .text_size(theme::BODY)
        .child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(count))
        .children(shown.map(line))
        .children((rest > 0).then(|| div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(format!("{rest} more"))))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;
    use agentmind_desktop::live::todo::from_text;

    #[test]
    fn a_long_list_shows_the_part_that_matters() {
        let list = |done: usize, open: usize| from_text(&("- [x] a\n".repeat(done) + &"- [ ] b\n".repeat(open)));
        assert_eq!([shown(&list(1, 2)), shown(&list(0, 20)), shown(&list(10, 10)), shown(&list(20, 0)), shown(&list(9, 1))], [0..3, 0..8, 9..17, 12..20, 2..10]);
    }
}
