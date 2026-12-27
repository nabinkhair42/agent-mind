//! The colors that people have to tell apart.

use super::super::accents::colors;
use super::*;
use agentmind_desktop::layout::Accent;
// The kit has a `test` of its own.
use core::prelude::v1::test;

/// Red, green, blue and how much covers what is below, each from 0 to 1.
fn parse(color: &str) -> [f32; 4] {
    let part = |ix: usize| color.get(ix..ix + 2).map_or(1., |hex| u8::from_str_radix(hex, 16).unwrap() as f32 / 255.);
    [part(1), part(3), part(5), part(7)]
}

fn over(top: [f32; 4], below: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|ix| if ix == 3 { 1. } else { top[ix] * top[3] + below[ix] * (1. - top[3]) })
}

fn contrast(text: [f32; 4], below: [f32; 4]) -> f32 {
    let light = |c: [f32; 4]| {
        let part = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2]) + 0.05
    };
    let (a, b) = (light(over(text, below)), light(below));
    a.max(b) / a.min(b)
}

#[test]
fn text_can_be_read_wherever_it_stands() {
    let looks = Accent::ALL.into_iter().flat_map(|(_, accent)| [("light", accent), ("dark", accent)]);
    for (look, accent) in looks {
        let c = &colors(accent, look == "dark");
        let clear = "#00000000";
        let mut pairs = vec![(c.ink, c.bubble, clear), (c.quiet, c.composer, clear)];
        pairs.extend(
            [c.filled, c.filled_top, c.filled_hover, c.filled_hover_top, c.danger_fill, c.danger_hover]
                .map(|below| (c.on_filled, below, clear)),
        );
        for state in [clear, c.hover] {
            pairs.push((c.label, c.side, state));
            pairs.extend([c.quiet, c.danger, c.added].map(|text| (text, c.raised, state)));
        }
        for state in [clear, c.hover, c.selected] {
            pairs.extend([(c.title, c.side, state), (c.title, c.canvas, state)]);
            pairs.extend(
                [c.canvas, c.tray]
                    .iter()
                    .flat_map(|below| [c.ink, c.quiet, c.danger, c.added].map(|text| (text, *below, state))),
            );
        }
        pairs.extend([c.canvas, c.side, c.tray, c.raised, c.composer].map(|below| (c.accent, below, clear)));
        pairs.extend([(c.danger, c.composer, clear), (c.ink, c.composer, clear), (c.ink, c.raised, c.selected)]);
        let merged = format!("#{:06x}", MERGED[(look == "dark") as usize]);
        // A red row of a menu, and its light.
        let light = format!("{}{:02x}", c.danger, (RED_LIGHT * 255.).round() as u8);
        pairs.extend([(&*merged, c.raised, clear), (c.danger, c.raised, &light)]);
        for (text, below, state) in pairs {
            let found = contrast(parse(text), over(parse(state), parse(below)));
            assert!(found >= 4.5, "{look}: {text} on {below} with {state} is {found:.2}");
        }
        let amber = parse(&format!("#{:06x}", AMBER[(look == "dark") as usize]));
        assert!(
            [c.canvas, c.composer, c.raised].iter().all(|below| contrast(amber, parse(below)) >= 3.),
            "{look}: the amber ring"
        );
        // The parts of the bar by type, against the page and against each other.
        let greys = KIND_GREYS[(look == "dark") as usize].map(|grey| parse(&format!("#{grey:06x}")));
        for (ix, grey) in greys.iter().enumerate() {
            assert!(contrast(*grey, parse(c.canvas)) >= 3., "{look}: part {ix} on the page");
            assert!(greys[..ix].iter().all(|other| contrast(*grey, *other) >= 1.6), "{look}: part {ix} beside another");
        }
        // The word for a state, on its tint.
        for (color, below) in [c.accent, c.added, c.danger, c.quiet]
            .iter()
            .flat_map(|color| [c.canvas, c.side, c.tray, c.raised, c.composer].map(|below| (*color, below)))
        {
            let strong = |color: &str, strength: f32| {
                let [r, g, b, _] = parse(color);
                [r, g, b, strength]
            };
            let found = contrast(over(strong(c.ink, CLOSER), parse(color)), over(strong(color, TINT), parse(below)));
            assert!(found >= 4.5, "{look}: {color} on its tint on {below} is {found:.2}");
        }
        // The kit's own strengths: 0.12 for a changed line, 0.3 more for a changed word.
        for tint in [c.removed_tint, c.added_tint] {
            let fill = |strength: f32| {
                let [r, g, b, a] = parse(tint);
                [r, g, b, a * strength]
            };
            let line = over(fill(0.12), parse(c.canvas));
            for (text, below) in [(tint, line), (c.quiet, line), (c.ink, over(fill(0.3), line))] {
                let found = contrast(parse(text), below);
                assert!(found >= 4.5, "{look}: {text} on a changed line of {tint} is {found:.2}");
            }
        }
    }
}
