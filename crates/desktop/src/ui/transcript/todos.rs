//! The list of things an agent has to do, with what is over and what it works on.

use crate::theme;
use crate::ui::{panel, secret};
use agentmind_desktop::app::shown_path;
use agentmind_desktop::live::{Todo, todo::State};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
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
    let rest = all.len() - shown.end;
    let last = shown.end - 1;
    let row = |ix: usize| {
        let (text, state) = (shown_path(&all[ix].text), all[ix].state);
        let (icon, says) = match state {
            State::Done => (Icon::new(IconName::CircleCheck), "Done"),
            State::Now => (Icon::new(assets::IconName::CircleDot), "Now"),
            State::Open => (Icon::new(assets::IconName::CircleDashed), "Open"),
        };
        let mark = if state == State::Now { theme.link } else { theme.muted_foreground };
        // The line joins the marks, as in Tallwatch's timeline.
        let joined = |on: bool| div().w(px(1.)).when(on, |d| d.bg(theme.muted_foreground.opacity(0.35)));
        let marks = v_flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .child(joined(ix > shown.start).h(px(1.)))
            .child(icon.with_size(theme::SMALL_ICON).text_color(mark))
            .child(joined(ix < last || rest > 0).flex_1());
        let words = div()
            .flex_1()
            .min_w_0()
            .line_height(theme::CODE_LINE)
            .when(ix < last || rest > 0, |d| d.pb(theme::CLOSE))
            .map(|d| match state {
                State::Done => d.text_color(theme.muted_foreground),
                State::Now => d.font_weight(FontWeight::MEDIUM),
                State::Open => d,
            })
            .child(secret::whole("to-do", &text, cx));
        h_flex()
            .id(ix)
            .role(Role::ListItem)
            .aria_label(format!("{says}: {text}"))
            .w_full()
            .items_stretch()
            .gap(theme::CLOSE)
            .child(marks)
            .child(words)
    };
    let small = || div().text_size(theme::SMALL).text_color(theme.muted_foreground).font_features(theme::numbers());
    panel::tray(cx)
        .id(id)
        .role(Role::List)
        .aria_label(format!("To do, {count}"))
        .w_full()
        .text_size(theme::BODY)
        .child(
            h_flex().justify_between().px(theme::NEAR).pt(px(2.)).pb(px(6.)).child("To do").child(small().child(count)),
        )
        .child(
            panel::card(cx).p(theme::NEAR).children(shown.clone().map(row)).children(
                (rest > 0).then(|| small().pl(theme::SMALL_ICON + theme::CLOSE).child(format!("{rest} more"))),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use agentmind_desktop::live::todo::from_text;
    use core::prelude::v1::test;

    #[test]
    fn a_long_list_shows_the_part_that_matters() {
        let list = |done: usize, open: usize| from_text(&("- [x] a\n".repeat(done) + &"- [ ] b\n".repeat(open)));
        assert_eq!(
            [shown(&list(1, 2)), shown(&list(0, 20)), shown(&list(10, 10)), shown(&list(20, 0)), shown(&list(9, 1))],
            [0..3, 0..8, 9..17, 12..20, 2..10]
        );
    }
}
