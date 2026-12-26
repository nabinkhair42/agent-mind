//! The tokens of each hour or day as one smooth area, with the value of the nearest one under the pointer.

use crate::theme;
use agentmind_desktop::{chart, words};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::plot::{IntoPlot, Plot, TooltipState};
use gpui_kit::*;

/// The spaces between the lines of the grid.
const LINES: i64 = 4;
/// About how many straight pieces the smooth line has.
const PIECES: usize = 400;

type Point = (SharedString, f64);
type Area = AreaChart<Point, SharedString, f64>;

/// Two charts of the kit in one place: a line of many small pieces, which is drawn, and the real values, which the pointer
/// finds. The kit's own smooth line would fall below zero beside a peak.
#[derive(IntoPlot)]
struct Smooth {
    drawn: Area,
    real: Area,
    label: SharedString,
}

impl Plot for Smooth {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        self.drawn.paint(bounds, window, cx);
    }

    fn id(&self) -> Option<ElementId> {
        Some("tokens-by-time".into())
    }

    fn accessibility_label(&self) -> Option<SharedString> {
        Some(self.label.clone())
    }

    fn tooltip_state(&self, position: gpui::Point<Pixels>, bounds: Bounds<Pixels>, cx: &App) -> Option<TooltipState> {
        self.real.tooltip_state(position, bounds, cx)
    }

    fn tooltip(
        &self,
        state: &TooltipState,
        cursor: gpui::Point<Pixels>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.real.tooltip(state, cursor, bounds, window, cx)
    }
}

/// `times` are as in `Used`, and `values` the tokens of each, or their `cost`.
pub fn draw(times: &[String], values: &[i64], cost: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let today = times.last().map(|last| last.split(' ').next().unwrap_or_default()).unwrap_or_default();
    let most = values.iter().enumerate().max_by_key(|(_, n)| **n).map(|(ix, n)| (words::time(&times[ix], today), *n));
    // No line stands for less than a cent.
    let least = if cost { 10_000 * LINES } else { 0 };
    let step = chart::step(most.as_ref().map_or(0, |(_, n)| *n).max(least), LINES);
    type Say = fn(i64) -> String;
    let unit = if cost { "Cost" } else { "Tokens" };
    let whole: Say = if cost { words::money } else { |n| words::number(n as usize) };
    let short: Say = if cost { words::money_short } else { words::tokens };
    let area = |points: Vec<Point>| {
        let area = AreaChart::new(points)
            .x(|(name, _)| name.clone())
            .y(|(_, n)| *n)
            .stroke(theme.link)
            .fill(theme.link.opacity(0.1))
            .linear()
            .name(unit);
        area.x_axis(false)
            .y_domain(0., (step * LINES) as f64)
            .y_padding(0., 0.)
            .grid_dashed(false)
            .tooltip_value(move |_, _, n| whole(n as i64).into())
    };
    let exact: Vec<f64> = values.iter().map(|n| *n as f64).collect();
    let between = (PIECES / values.len().max(1)).max(4);
    let drawn = area(chart::smooth(&exact, between).into_iter().map(|n| (SharedString::default(), n)).collect());
    let real = area(times.iter().zip(exact).map(|(time, n)| (words::time(time, today).into(), n)).collect());
    let label =
        most.map(|(when, n)| format!("{unit} over time. The most was {} at {when}.", whole(n))).unwrap_or_default();

    let name = || {
        div()
            .absolute()
            .text_size(theme::SMALL)
            .line_height(theme::APART)
            .text_color(theme.muted_foreground)
            .font_features(theme::numbers())
    };
    let lines = (0..=LINES).map(|n| {
        name().right_0().top(relative(1. - n as f32 / LINES as f32)).mt(-theme::APART / 2.).child(short(step * n))
    });
    // The first, the middle and the last are enough to find the others.
    let last = times.len().saturating_sub(1);
    let below = [0, last.div_ceil(2), last]
        .into_iter()
        .enumerate()
        .filter(|(place, ix)| *place == 0 || *ix > (*place - 1) * last.div_ceil(2))
        .map(|(place, ix)| {
            let words = name().child(words::time_short(&times[ix]));
            match place {
                0 => words.left_0(),
                1 => words
                    .left(relative(ix as f32 / last as f32))
                    .w(theme::CHART_NAME)
                    .ml(-theme::CHART_NAME / 2.)
                    .text_center(),
                _ => words.right_0(),
            }
        });
    let plot = div().relative().size_full().border_b_1().border_color(theme.border).child(Smooth {
        drawn,
        real,
        label: label.into(),
    });
    let plot = div().flex_1().min_w_0().h_full().child(plot);
    div()
        .child(
            div()
                .flex()
                .gap(theme::NEAR)
                .h(theme::CHART)
                .child(div().relative().flex_none().w(theme::CHART_NAMES).h_full().children(lines))
                .child(plot),
        )
        .child(div().relative().h(theme::APART).mt(theme::CLOSE).ml(theme::CHART_NAMES + theme::NEAR).children(below))
}
