//! Every size, space and color the window uses. Change the look here and nowhere else.

use agentmind_desktop::layout::Look;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{App, FontFeatures, Hsla, Pixels, Point, SharedString, Size, Window, WindowAppearance, px};
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

/// Text sizes.
pub const TINY: Pixels = px(11.);
pub const SMALL: Pixels = px(12.);
pub const BODY: Pixels = px(13.);
pub const READING: Pixels = px(14.);
/// The line height of text that is read rather than scanned, as a multiple of its size.
pub const READING_LINES: f32 = 1.57;

/// Spaces between things: inside a group, between groups, and around a screen.
pub const TIGHT: Pixels = px(4.);
pub const CLOSE: Pixels = px(8.);
pub const NEAR: Pixels = px(12.);
pub const APART: Pixels = px(16.);
pub const WIDE: Pixels = px(24.);

/// One line of code in a message.
pub const CODE_LINE: Pixels = px(20.);
/// The bar drawn in place of a secret. Lower than every line of text, so it never moves one.
pub const SECRET_WIDTH: Pixels = px(56.);
pub const SECRET_HEIGHT: Pixels = px(9.);

pub const RADIUS: Pixels = px(8.);
pub const SMALL_RADIUS: Pixels = px(4.);
/// A panel: a grey tray around a raised surface. The space between them is the difference of the corners.
pub const TRAY_RADIUS: Pixels = px(13.);
pub const SURFACE_RADIUS: Pixels = px(9.);
/// An agent's mark, and the small icons beside text.
pub const MARK: Pixels = px(12.);
pub const SMALL_ICON: Pixels = px(14.);
pub const COLUMN_HEADER: Pixels = px(48.);
pub const DOT: Pixels = px(7.);

pub const WINDOW: Size<Pixels> = Size { width: px(1360.), height: px(860.) };
pub const SMALLEST_WINDOW: Size<Pixels> = Size { width: px(560.), height: px(420.) };
/// The top row of every page and of the sidebar.
pub const HEADER: Pixels = px(52.);
/// The space at the sides of a page.
pub const PAGE: Pixels = px(20.);
/// What the Mac's window buttons take from the left edge of the window.
pub const TRAFFIC_LIGHTS_WIDTH: Pixels = px(84.);
pub const SIDEBAR: Pixels = px(257.);
pub const STRIP: Pixels = px(49.);
/// From this width up the sidebar can be open.
pub const ROOMY: Pixels = px(1000.);
pub const NAV_ROW: Pixels = px(32.);
pub const NAV_SMALL: Pixels = px(28.);
pub const FOOTER: Pixels = px(60.);
pub const ICON: Pixels = px(16.);
/// Centers the Mac's window buttons in the top row.
pub const TRAFFIC_LIGHTS: Point<Pixels> = Point { x: px(16.), y: px(19.) };
pub const PANEL_HEADER: Pixels = px(40.);
pub const NOTE_WIDTH: Pixels = px(280.);
pub const DIALOG_WIDTH: Pixels = px(520.);
pub const SEARCH_WIDTH: Pixels = px(620.);
pub const SEARCH_HEIGHT: Pixels = px(460.);

/// The board. The column headings stay, the cards below them scroll.
pub const COLUMN_WIDTH: Pixels = px(232.);
pub const COLUMN_GAP: Pixels = px(14.);
/// What a card is taken to need until it has been drawn once, for the scrollbar.
pub const CARD_GUESS: Pixels = px(150.);
/// How far outside the view cards are kept ready.
pub const CARDS_AHEAD: Pixels = px(600.);
pub const FINISHED_ROW: Pixels = px(58.);

/// The most the list of queued follow-ups takes before it scrolls.
pub const QUEUE: Pixels = px(168.);
/// What marks the selected row of a list.
pub const MARKER: Pixels = px(2.);
/// Rows in the search results and the list of changed files.
pub const HIT_ROW: Pixels = px(60.);
pub const FILE_ROW: Pixels = px(30.);
/// The space and the round corners of a row that lies free in a list.
pub const ROW_SIDE: Pixels = px(6.);
pub const ROW_RADIUS: Pixels = px(7.);

/// The conversation's column, and the round corners in it.
pub const MEASURE: Pixels = px(620.);
pub const BUBBLE_RADIUS: Pixels = px(18.);
/// The tabs above the changes.
pub const TAB: Pixels = px(30.);
pub const SEND: Pixels = px(28.);
/// Below this width, without the sidebar, the session view shows the conversation or the changes, not both.
pub const NARROW: Pixels = px(720.);
pub const SMALLEST_CONVERSATION: Pixels = px(340.);
/// From this width up there is room for a diff side by side.
pub const SIDE_BY_SIDE: Pixels = px(720.);

/// Black, white and pure greys, with blue as the only accent. Red and green are for errors and diffs alone.
struct Colors {
    canvas: &'static str,
    side: &'static str,
    /// Panels, code and other sunken places.
    tray: &'static str,
    surface: &'static str,
    raised: &'static str,
    hover: &'static str,
    selected: &'static str,
    line: &'static str,
    /// The line around a card under the pointer.
    strong: &'static str,
    ink: &'static str,
    quiet: &'static str,
    /// Links, the focus ring, the caret and the marker of what is selected.
    accent: &'static str,
    /// The same blue and red, for text on a tray.
    accent_on_tray: &'static str,
    danger_on_tray: &'static str,
    /// The main button. Darker than `accent` in the dark look, so its white label stays readable.
    filled: &'static str,
    filled_hover: &'static str,
    on_filled: &'static str,
    danger: &'static str,
    added: &'static str,
    /// The bar that stands in for a secret.
    secret: &'static str,
    /// What the person said.
    bubble: &'static str,
}

const LIGHT: Colors = Colors {
    canvas: "#ffffff",
    side: "#fafafa",
    tray: "#f5f5f5",
    surface: "#ffffff",
    raised: "#ffffff",
    hover: "#f5f5f5",
    selected: "#e5e5e5",
    line: "#e5e5e5",
    strong: "#c9c9c9",
    ink: "#0a0a0a",
    quiet: "#636363",
    accent: "#1447e6",
    accent_on_tray: "#1447e6",
    danger_on_tray: "#c8102e",
    filled: "#1447e6",
    filled_hover: "#193cb8",
    on_filled: "#ffffff",
    danger: "#c8102e",
    added: "#166b2f",
    secret: "#b5b5b5",
    bubble: "#e6edfd",
};

const DARK: Colors = Colors {
    canvas: "#0a0a0a",
    side: "#171717",
    tray: "#262626",
    surface: "#171717",
    raised: "#262626",
    hover: "#262626",
    selected: "#333333",
    line: "#ffffff1a",
    strong: "#474747",
    ink: "#fafafa",
    quiet: "#a1a1a1",
    accent: "#2b7fff",
    accent_on_tray: "#5b9bff",
    danger_on_tray: "#ff6467",
    filled: "#193cb8",
    filled_hover: "#1447e6",
    on_filled: "#eff6ff",
    danger: "#ff6467",
    added: "#4ac26b",
    secret: "#5c5c5c",
    bubble: "#1c398e",
};

/// Gives both looks and the fonts to the kit. Call `show` next.
pub fn apply(cx: &mut App) {
    let fonts = [
        include_bytes!("../fonts/Geist-Regular.ttf").as_slice(),
        include_bytes!("../fonts/Geist-Medium.ttf"),
        include_bytes!("../fonts/Geist-SemiBold.ttf"),
        include_bytes!("../fonts/PaperMono-Regular.ttf"),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).into()) {
        eprintln!("agentmind: the system's own font is used: {e}");
    }
    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(config(&LIGHT, ThemeMode::Light));
        theme.dark_theme = Rc::new(config(&DARK, ThemeMode::Dark));
    });
}

/// Without a window this uses what the computer said at launch. Linux says light then, and the truth a moment later.
pub fn show(look: Look, window: Option<&mut Window>, cx: &mut App) {
    let fixed = match look {
        Look::System => None,
        Look::Light => Some(WindowAppearance::Light),
        Look::Dark => Some(WindowAppearance::Dark),
    };
    // Only a Mac draws something of its own here: the window's frame and menus.
    cx.set_window_appearance(fixed);
    match fixed {
        Some(look) => Theme::change(look, window, cx),
        None => Theme::sync_system_appearance(window, cx),
    }
}

/// Digits of one width, for times and counts.
pub fn numbers() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

pub fn blue_on_tray(theme: &Theme) -> Hsla {
    theme.chart_1
}

pub fn red_on_tray(theme: &Theme) -> Hsla {
    theme.chart_2
}

/// The line around a card under the pointer.
pub fn strong_line(theme: &Theme) -> Hsla {
    theme.chart_3
}

/// The box around what the person said.
pub fn bubble(theme: &Theme) -> Hsla {
    theme.chart_4
}

/// The kit has no name for this color, so it travels as the one for placeholders, which AgentMind does not use.
pub fn secret(theme: &Theme) -> Hsla {
    theme.skeleton
}

fn config(c: &Colors, mode: ThemeMode) -> ThemeConfig {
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
        let grey = serde_json::from_value(serde_json::json!({ "color": "#5c5c5c" })).ok();
        (syntax.comment, syntax.comment_doc, syntax.link_uri) = (grey, grey, grey);
        (syntax.attribute, syntax.boolean, syntax.constant, syntax.variable_special) = (syntax.type_, syntax.type_, syntax.type_, syntax.type_);
        (syntax.string_special, syntax.string_special_symbol) = (syntax.string, syntax.string);
    }
    config.highlight = Some(code);
    config.font_family = Some("Geist".into());
    config.mono_font_family = Some("Paper Mono".into());
    config.font_size = Some(16.);
    config.mono_font_size = Some(12.5);
    config.radius = Some(6);
    config.radius_lg = Some(10);
    config.shadow = Some(false);
    let to = &mut config.colors;
    for (color, places) in [
        (c.canvas, vec![&mut to.title_bar]),
        (c.side, vec![&mut to.sidebar]),
        (c.tray, vec![&mut to.muted, &mut to.tab_bar_segmented, &mut to.group_box]),
        (c.surface, vec![&mut to.background, &mut to.list]),
        (c.raised, vec![&mut to.popover, &mut to.tab_active]),
        (c.hover, vec![&mut to.secondary, &mut to.list_hover]),
        // The kit's `accent` is the highlighted row of a menu, which lies on `raised`; `hover` does not show there.
        (
            c.selected,
            vec![&mut to.accent, &mut to.secondary_hover, &mut to.secondary_active, &mut to.list_active, &mut to.sidebar_accent],
        ),
        (c.line, vec![&mut to.border, &mut to.input, &mut to.title_bar_border, &mut to.sidebar_border]),
        (
            c.ink,
            vec![
                &mut to.foreground,
                &mut to.accent_foreground,
                &mut to.secondary_foreground,
                &mut to.popover_foreground,
                &mut to.sidebar_foreground,
                &mut to.sidebar_accent_foreground,
                &mut to.tab_active_foreground,
            ],
        ),
        (c.quiet, vec![&mut to.muted_foreground, &mut to.tab_foreground]),
        (c.accent, vec![&mut to.ring, &mut to.link, &mut to.link_hover, &mut to.link_active, &mut to.caret, &mut to.list_active_border]),
        (c.filled, vec![&mut to.primary, &mut to.button_primary]),
        (
            c.filled_hover,
            vec![&mut to.primary_hover, &mut to.primary_active, &mut to.button_primary_hover, &mut to.button_primary_active],
        ),
        (c.on_filled, vec![&mut to.primary_foreground, &mut to.button_primary_foreground]),
        (c.danger, vec![&mut to.danger]),
        (c.added, vec![&mut to.success]),
        (c.secret, vec![&mut to.skeleton]),
        // AgentMind draws no charts, so their names carry the colors the kit has none for.
        (c.accent_on_tray, vec![&mut to.chart_1]),
        (c.danger_on_tray, vec![&mut to.chart_2]),
        (c.strong, vec![&mut to.chart_3]),
        (c.bubble, vec![&mut to.chart_4]),
        // Without this the kit paints a track over the end of every row.
        ("#ffffff00", vec![&mut to.scrollbar]),
    ] {
        for place in places {
            *place = hex(color);
        }
    }
    config
}
