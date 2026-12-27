//! Every color of the light and the dark look, and what each one means.

use agentmind_desktop::app::Part;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{Hsla, SharedString};

/// In the light and the dark look, like the amber of a context window that fills up and of a subscription that runs out.
const AMBER: [u32; 2] = [0xb26a00, 0xe0a030];
const MERGED: [u32; 2] = [0x7a3fd1, 0xb795f5];
/// Input, cache read, cache write and output, in the light and the dark look. Greys, so that nobody has to tell colors
/// apart, and those beside each other differ the most.
const KIND_GREYS: [[u32; 4]; 2] = [[0x6a6a6a, 0x929292, 0x474747, 0x1c1c1c], [0x8e8e8e, 0x676767, 0xb9b9b9, 0xededed]];
/// From these percentages on, a context window that fills up stands out, and one that is almost full.
const FILLS_UP: i64 = 70;
const ALMOST_FULL: i64 = 90;
/// The parts of `Part::ALL`, in the light and the dark look. Each two beside each other differ also for somebody who does
/// not see every color, and a sign and a name always stand with them. The last two are greys.
const PARTS: [[u32; 9]; 2] = [
    [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xa3a3a3, 0x737373],
    [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0x6e6e6e, 0x9a9a9a],
];

/// The strength of a tint, and how far its word is mixed with the color of the text.
const TINT: f32 = 0.12;
const CLOSER: f32 = 0.2;
/// The light behind a red row of a menu.
pub const RED_LIGHT: f32 = 0.1;

/// Soft greys, with blue as the only accent. What red and green mean stands in docs/design.md.
pub(super) struct Colors {
    /// Pages, the side panel and the changes.
    canvas: &'static str,
    side: &'static str,
    /// Cards, code and chips.
    tray: &'static str,
    /// What lies on a tray, and menus.
    raised: &'static str,
    composer: &'static str,
    /// These two let the grey below them through, so they work on all of the above.
    hover: &'static str,
    selected: &'static str,
    line: &'static str,
    /// Around fields and buttons in dialogs, which have no grey of their own.
    field: &'static str,
    ink: &'static str,
    quiet: &'static str,
    /// Names and labels in the sidebar.
    title: &'static str,
    label: &'static str,
    /// Links, the focus ring, the caret and whatever waits for the person.
    accent: &'static str,
    /// The main button. It is a little lighter at its top, by these two.
    filled: &'static str,
    filled_hover: &'static str,
    filled_top: &'static str,
    filled_hover_top: &'static str,
    on_filled: &'static str,
    /// Every other button. See-through, so it is a button on any surface.
    normal: &'static str,
    normal_hover: &'static str,
    danger: &'static str,
    /// A button that takes something away for good.
    danger_fill: &'static str,
    danger_hover: &'static str,
    added: &'static str,
    /// The kit makes the fills of a diff from these two, and draws its signs with them. Half clear, so that the
    /// fills are soft, and strong enough for the signs.
    removed_tint: &'static str,
    added_tint: &'static str,
    /// The bar that stands in for a secret.
    secret: &'static str,
    /// What the person said.
    bubble: &'static str,
}

impl Colors {
    /// With another accent: `accent`, `filled`, `filled_top`, `filled_hover`, `filled_hover_top` and `bubble`.
    pub(super) fn with(self, shades: [&'static str; 6]) -> Self {
        let [accent, filled, filled_top, filled_hover, filled_hover_top, bubble] = shades;
        Self { accent, filled, filled_top, filled_hover, filled_hover_top, bubble, ..self }
    }

    pub(super) fn accent(&self) -> &'static str {
        self.accent
    }
}

pub(super) const LIGHT: Colors = Colors {
    canvas: "#ffffff",
    side: "#f5f6f7",
    tray: "#f4f4f4",
    raised: "#ffffff",
    composer: "#f1f1f1",
    hover: "#0000000a",
    selected: "#00000012",
    line: "#ececec",
    field: "#d6d6d6",
    ink: "#1c1c1c",
    quiet: "#626262",
    title: "#30363a",
    label: "#61666a",
    accent: "#1450d8",
    filled: "#1f5fd0",
    filled_hover: "#1a52b5",
    filled_top: "#356fd5",
    filled_hover_top: "#3163bc",
    on_filled: "#ffffff",
    normal: "#1c1c1c1f",
    normal_hover: "#1c1c1c18",
    danger: "#c0142e",
    danger_fill: "#c0142e",
    danger_hover: "#a81127",
    added: "#166b2f",
    removed_tint: "#9c0018b8",
    added_tint: "#00401ab8",
    secret: "#b5b5b5",
    bubble: "#e4edfb",
};

pub(super) const DARK: Colors = Colors {
    canvas: "#181818",
    side: "#1f2225",
    tray: "#242424",
    raised: "#2e2e2e",
    composer: "#343434",
    hover: "#ffffff0d",
    selected: "#ffffff14",
    line: "#282828",
    field: "#404040",
    ink: "#ededed",
    quiet: "#a3a6a8",
    title: "#d2d6d7",
    label: "#909497",
    accent: "#629fff",
    filled: "#2a64c8",
    filled_hover: "#285cb6",
    filled_top: "#3f74ce",
    filled_hover_top: "#3e6cbd",
    on_filled: "#ffffff",
    normal: "#ededed1f",
    normal_hover: "#ededed18",
    danger: "#ff7b7d",
    danger_fill: "#c9253d",
    danger_hover: "#b31f35",
    added: "#5bc97b",
    removed_tint: "#ffa3a4b0",
    added_tint: "#7ce89aa0",
    secret: "#5c5c5c",
    bubble: "#183e76",
};

/// Errors and removed lines, as text. The kit's own `danger` and `success` are the tints of a diff.
pub fn danger(theme: &Theme) -> Hsla {
    theme.chart_1
}

/// Added lines, as text.
pub fn added(theme: &Theme) -> Hsla {
    theme.chart_2
}

/// A merged pull request, as people know it from GitHub.
pub fn merged(theme: &Theme) -> Hsla {
    gpui_kit::rgb(if theme.is_dark() { MERGED[1] } else { MERGED[0] }).into()
}

/// A context window that is so many percent full.
pub fn fullness(full: i64, theme: &Theme) -> Hsla {
    fills(full, FILLS_UP, theme)
}

/// The bar for how much of a subscription is used, in percent.
pub fn filling(used: i64, theme: &Theme) -> Hsla {
    fills(used, 75, theme)
}

/// Amber once there is not much room left, and red at the end.
fn fills(full: i64, from: i64, theme: &Theme) -> Hsla {
    match full {
        _ if full >= ALMOST_FULL => danger(theme),
        _ if full >= from => gpui_kit::rgb(AMBER[theme.is_dark() as usize]).into(),
        _ => theme.link,
    }
}

/// Input, cache read, cache write and output, for the bar on the page Usage.
pub fn kinds(theme: &Theme) -> [Hsla; 4] {
    KIND_GREYS[theme.is_dark() as usize].map(|grey| gpui_kit::rgb(grey).into())
}

/// A part of the context window.
pub fn part(part: Part, theme: &Theme) -> Hsla {
    gpui_kit::rgb(PARTS[theme.is_dark() as usize][part as usize]).into()
}

pub fn composer(theme: &Theme) -> Hsla {
    theme.chart_3
}

/// The tray behind the composer, one step closer to the page than the composer itself.
pub fn tray(theme: &Theme) -> Hsla {
    if theme.is_dark() { theme.muted } else { theme.background.blend(theme.muted.opacity(0.6)) }
}

/// A round button that has nothing to do yet. It still has to look like a button.
pub fn idle(theme: &Theme) -> Hsla {
    theme.foreground.opacity(0.12)
}

/// The tint behind the word for a state, and the word itself, which is a little closer to the color of the text.
pub fn tint(color: Hsla) -> Hsla {
    color.opacity(TINT)
}

pub fn on_tint(color: Hsla, theme: &Theme) -> Hsla {
    color.blend(theme.foreground.opacity(CLOSER))
}

/// The box around what the person said.
pub fn bubble(theme: &Theme) -> Hsla {
    theme.chart_4
}

/// A mark beside the conversation.
pub enum Mark {
    /// Under the pointer.
    Pointed,
    /// For the question in view.
    Here,
    Other,
}

pub fn mark(theme: &Theme, mark: Mark) -> Hsla {
    theme.foreground.opacity(match mark {
        Mark::Pointed => 1.,
        Mark::Here => 0.6,
        Mark::Other => 0.2,
    })
}

/// Labels and icons in the sidebar.
pub fn label(theme: &Theme) -> Hsla {
    theme.chart_5
}

/// The kit has no name for this color, so it travels as the one for placeholders, which AgentMind does not use.
pub fn secret(theme: &Theme) -> Hsla {
    theme.skeleton
}

pub(super) fn config(c: &Colors, mode: ThemeMode) -> ThemeConfig {
    let hex = |color: &'static str| Some(SharedString::new_static(color));
    let mut config = ThemeConfig::default();
    config.name = match mode {
        ThemeMode::Light => "AgentMind light".into(),
        ThemeMode::Dark => "AgentMind dark".into(),
    };
    config.mode = mode;
    let code = if mode == ThemeMode::Light { HighlightTheme::default_light() } else { HighlightTheme::default_dark() };
    let mut code = code.style.clone();
    if mode == ThemeMode::Light {
        // The kit's own are too pale on a changed line, or red, which is kept for errors and removed lines.
        let syntax = &mut code.syntax;
        let grey = serde_json::from_value(serde_json::json!({ "color": "#4d4d4d" })).ok();
        syntax.comment = grey;
        syntax.comment_doc = grey;
        syntax.link_uri = grey;
        syntax.attribute = syntax.type_;
        syntax.boolean = syntax.type_;
        syntax.constant = syntax.type_;
        syntax.variable_special = syntax.type_;
        (syntax.string_special, syntax.string_special_symbol) = (syntax.string, syntax.string);
    }
    config.highlight = Some(code);
    config.font_family = Some("Geist".into());
    config.mono_font_family = Some("Paper Mono".into());
    // The kit's controls take 0.875 of this for their text, so they get the 13 of everything around them.
    config.font_size = Some(15.);
    config.mono_font_size = Some(12.5);
    config.radius = Some(6);
    config.radius_lg = Some(10);
    config.shadow = Some(false);
    let to = &mut config.colors;
    for (color, places) in [
        (c.canvas, vec![&mut to.title_bar, &mut to.background, &mut to.list]),
        (c.side, vec![&mut to.sidebar]),
        (c.tray, vec![&mut to.muted, &mut to.tab_bar_segmented, &mut to.group_box]),
        (c.raised, vec![&mut to.popover, &mut to.tab_active]),
        (c.hover, vec![&mut to.secondary, &mut to.list_hover]),
        // The kit's `accent` is the highlighted row of a menu.
        (
            c.selected,
            vec![
                &mut to.accent,
                &mut to.secondary_hover,
                &mut to.secondary_active,
                &mut to.list_active,
                &mut to.sidebar_accent,
            ],
        ),
        (c.line, vec![&mut to.border, &mut to.title_bar_border, &mut to.sidebar_border]),
        (c.field, vec![&mut to.input]),
        (
            c.ink,
            vec![
                &mut to.foreground,
                &mut to.accent_foreground,
                &mut to.secondary_foreground,
                &mut to.popover_foreground,
                &mut to.tab_active_foreground,
            ],
        ),
        (c.title, vec![&mut to.sidebar_foreground, &mut to.sidebar_accent_foreground]),
        (c.quiet, vec![&mut to.muted_foreground, &mut to.tab_foreground]),
        (
            c.accent,
            vec![
                &mut to.ring,
                &mut to.link,
                &mut to.link_hover,
                &mut to.link_active,
                &mut to.caret,
                &mut to.list_active_border,
            ],
        ),
        (c.filled, vec![&mut to.primary]),
        (c.filled_hover, vec![&mut to.primary_hover, &mut to.primary_active]),
        (c.normal, vec![&mut to.button_secondary]),
        (c.normal_hover, vec![&mut to.button_secondary_hover, &mut to.button_secondary_active]),
        (c.danger_fill, vec![&mut to.button_danger]),
        (c.danger_hover, vec![&mut to.button_danger_hover, &mut to.button_danger_active]),
        (
            c.on_filled,
            vec![&mut to.primary_foreground, &mut to.button_primary_foreground, &mut to.button_danger_foreground],
        ),
        (c.removed_tint, vec![&mut to.danger]),
        (c.added_tint, vec![&mut to.success]),
        (c.secret, vec![&mut to.skeleton]),
        // The one chart, on the page Usage, says its colors itself, so these names carry the colors the kit has none for.
        (c.danger, vec![&mut to.chart_1]),
        (c.added, vec![&mut to.chart_2]),
        (c.composer, vec![&mut to.chart_3]),
        (c.bubble, vec![&mut to.chart_4]),
        (c.label, vec![&mut to.chart_5]),
        // Without this the kit paints a track over the end of every row.
        ("#ffffff00", vec![&mut to.scrollbar]),
    ] {
        for place in places {
            *place = hex(color);
        }
    }
    let lit = |top: &str, below: &str| Some(SharedString::from(format!("linear-gradient(to bottom, {top}, {below})")));
    to.button_primary = lit(c.filled_top, c.filled);
    to.button_primary_hover = lit(c.filled_hover_top, c.filled_hover);
    to.button_primary_active = to.button_primary_hover.clone();
    config
}

#[cfg(test)]
mod tests;
