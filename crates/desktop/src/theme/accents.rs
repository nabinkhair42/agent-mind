//! The accent colors that a person can choose. Red and green are not among them, because they mean something else.

use super::colors::{Colors, DARK, LIGHT};
use agentmind_desktop::layout::Accent;
use gpui_kit::Hsla;
use gpui_kit::component::Theme;

/// What `Colors::with` takes, as light and as strong as in the blue one, in the light and the dark look.
type Shades = [[&'static str; 6]; 2];

const VIOLET: Shades = [
    ["#6b35cc", "#6f48c7", "#7a5bcc", "#603ead", "#6d52b4", "#eceaf9"],
    ["#aa90fc", "#7050bf", "#7c62c6", "#664aae", "#735cb6", "#433271"],
];
const PINK: Shades = [
    ["#ad0266", "#b2236d", "#bb3f79", "#9b1e5e", "#a53a6b", "#f9e7ed"],
    ["#f17aac", "#ae336e", "#b74a7b", "#9f3165", "#a94773", "#682342"],
];
const ORANGE: Shades = [
    ["#9c4103", "#a74604", "#bb4e00", "#913c01", "#a74501", "#f9e8e1"],
    ["#f28249", "#aa4704", "#bb5415", "#9d4102", "#ad501b", "#6a2a01"],
];
const TEAL: Shades = [
    ["#016f6d", "#077774", "#05817f", "#076765", "#017774", "#ddf1f0"],
    ["#00b7b3", "#037977", "#048380", "#066f6d", "#097f7c", "#014a48"],
];
const GRAPHITE: Shades = [
    ["#3a3a3a", "#3d3d3d", "#4a4a4a", "#2e2e2e", "#3d3d3d", "#ececec"],
    ["#d6d6d6", "#696969", "#757575", "#616161", "#6f6f6f", "#404040"],
];

pub(super) fn colors(accent: Accent, dark: bool) -> Colors {
    let look = if dark { DARK } else { LIGHT };
    let shades = match accent {
        Accent::Blue => return look,
        Accent::Violet => VIOLET,
        Accent::Pink => PINK,
        Accent::Orange => ORANGE,
        Accent::Teal => TEAL,
        Accent::Graphite => GRAPHITE,
    };
    look.with(shades[dark as usize])
}

pub fn swatch(accent: Accent, theme: &Theme) -> Hsla {
    let hex = colors(accent, theme.is_dark()).accent();
    gpui_kit::rgb(u32::from_str_radix(&hex[1..], 16).unwrap_or_default()).into()
}

/// The page, the sidebar, a card, the text and the accent of a look, for a small picture of the window.
pub fn sample(accent: Accent, dark: bool) -> [Hsla; 5] {
    colors(accent, dark)
        .sample()
        .map(|hex| gpui_kit::rgb(u32::from_str_radix(&hex[1..7], 16).unwrap_or_default()).into())
}
