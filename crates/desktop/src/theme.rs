//! Every size, space and color the window uses. Change the look here and nowhere else.

use agentmind_desktop::app::Part;
use agentmind_desktop::layout::Look;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::base::Edges;
use gpui_kit::{Anchor, App, FontFeatures, Hsla, Pixels, Point, SharedString, Size, Window, WindowAppearance, px};
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Text sizes.
pub const SMALL: Pixels = px(12.);
pub const BODY: Pixels = px(13.);
pub const READING: Pixels = px(14.);
/// The question on the New task page, and the name of a page in Settings. The largest text.
pub const HEADING: Pixels = px(24.);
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
/// The most height of what a step printed, which scrolls in itself.
pub const PRINTED: Pixels = px(300.);
/// The bar drawn in place of a secret. Lower than every line of text, so it never moves one.
pub const SECRET_WIDTH: Pixels = px(56.);
pub const SECRET_HEIGHT: Pixels = px(9.);

/// How long something takes to go to another place. No time at all when the system asks for less motion.
pub const MOVE: Duration = Duration::from_millis(120);

pub const RADIUS: Pixels = px(8.);
pub const SMALL_RADIUS: Pixels = px(4.);
/// A panel: a grey tray around a raised surface. The space between them is the difference of the corners.
pub const TRAY_RADIUS: Pixels = px(13.);
pub const SURFACE_RADIUS: Pixels = px(9.);
/// Buttons, with the sizes, paddings and corners of Tallwatch: the usual height, that of a row or a toast, and the space beside their words.
pub const BUTTON: Pixels = px(32.);
pub const SMALL_BUTTON: Pixels = px(28.);
pub const BUTTON_SIDE: Pixels = px(10.);
/// The word for a state on its tint.
pub const BADGE: Pixels = px(20.);
/// Toasts lie at the bottom right, this wide and this far from the edges.
pub const TOAST: Pixels = px(356.);
pub const TOAST_EDGE: Pixels = px(16.);
/// An agent's mark, and the small icons beside text.
pub const MARK: Pixels = px(12.);
pub const SMALL_ICON: Pixels = px(14.);
pub const COLUMN_HEADER: Pixels = px(40.);
pub const DOT: Pixels = px(7.);

pub const WINDOW: Size<Pixels> = Size { width: px(1360.), height: px(860.) };
pub const SMALLEST_WINDOW: Size<Pixels> = Size { width: px(560.), height: px(420.) };
/// The top row of every page and of the sidebar.
pub const HEADER: Pixels = px(52.);
/// The space at the sides of a page.
pub const PAGE: Pixels = px(20.);
/// What the Mac's window buttons take from the left edge of the window. The sidebar's button stands after them.
pub const TRAFFIC_LIGHTS_WIDTH: Pixels = px(84.);
/// The sidebar as it comes, with the line at its side, and how narrow and how wide a person can make it. On Windows its top row
/// also has the menu.
pub const SIDEBAR: Pixels = px(257.);
pub const SIDEBAR_WIDTHS: [Pixels; 2] = [px(if cfg!(windows) { 248. } else { 224. }), px(420.)];
pub const TOGGLE: Pixels = px(32.);
/// From this width up the sidebar stands beside the page. Below it, it lies over the page.
pub const ROOMY: Pixels = px(1000.);
pub const NAV_ROW: Pixels = px(30.);
/// Where the titles in the sidebar start: below the name of their project, after its icon.
pub const INDENT: Pixels = px(31.);
/// How long the end of a title that is too long takes to fade away.
pub const FADE: Pixels = px(24.);
pub const FOOTER: Pixels = px(52.);
pub const ICON: Pixels = px(16.);
/// The mark of AgentMind on the New task page.
pub const LOGO: Pixels = px(36.);
/// Centers the Mac's window buttons in the top row.
pub const TRAFFIC_LIGHTS: Point<Pixels> = Point { x: px(16.), y: px(19.) };
pub const PANEL_HEADER: Pixels = px(40.);
/// The longest title of a session in the header, and the width of its menu.
pub const TITLE: Pixels = px(280.);
/// At most this much of the name of a branch in the header.
pub const BRANCH: Pixels = px(180.);
/// The card beside a session in the sidebar.
pub const CARD: Pixels = px(300.);
pub const NOTE_WIDTH: Pixels = px(280.);
pub const DIALOG_WIDTH: Pixels = px(520.);
/// A question before something happens.
pub const QUESTION: Pixels = px(400.);
/// The list of keyboard shortcuts.
pub const SHORTCUTS: Pixels = px(380.);
/// The search, with the sizes of Tallwatch's command palette: a field and a list on one tray, and the keys below.
pub const PALETTE: Pixels = px(576.);
pub const PALETTE_TOP: Pixels = px(80.);
pub const PALETTE_FIELD: Pixels = px(40.);
pub const PALETTE_LIST: Pixels = px(320.);
/// The most of the window's height that the list takes.
pub const PALETTE_SHARE: f32 = 0.6;
pub const PALETTE_ROW: Pixels = px(32.);
pub const PALETTE_HEADING: Pixels = px(28.);
pub const PALETTE_KEYS: Pixels = px(32.);
pub const PALETTE_ICON_GAP: Pixels = px(10.);
pub const KEY: Pixels = px(20.);

/// The board. The column headings stay, the cards below them scroll.
pub const COLUMN_WIDTH: Pixels = px(232.);
pub const COLUMN_GAP: Pixels = px(14.);
/// The least that shows of a column which does not fit on the page, so that nobody misses it.
pub const PEEK: Pixels = px(24.);
/// What a card is taken to need until it has been drawn once, for the scrollbar.
pub const CARD_GUESS: Pixels = px(150.);
/// How far outside the view cards are kept ready.
pub const CARDS_AHEAD: Pixels = px(600.);
pub const FINISHED_ROW: Pixels = px(56.);

/// The queue stands on a tray behind the top of the composer, a little narrower than it. It takes at most this height,
/// and this part of the window, before it scrolls. The half row at its end shows that there is more.
pub const QUEUE: Pixels = px(180.);
pub const QUEUE_SHARE: f32 = 0.25;
pub const QUEUE_ROW: Pixels = px(32.);
pub const TRAY_INSET: Pixels = px(14.);
/// The name of another computer in the composer.
pub const COMPUTER: Pixels = px(144.);
/// The words beside Cancel and Send keep this width. Where they cannot, the buttons go below them.
pub const EDIT_NOTE: Pixels = px(240.);
/// A prompt box narrower than this shows the state of a session as a dot.
pub const NARROW_BOX: Pixels = px(480.);
/// The corners of a small button.
pub const MENU_ROW_RADIUS: Pixels = px(6.);
/// A menu above its button: at most this high, and this part of the window.
pub const CHOICES_MENU: Pixels = px(260.);
pub const CHOICES_SHARE: f32 = 0.4;
/// The list that floats above the composer has at most so many lines, each like a row of the search. The menu of the button
/// beside it, and a chosen file in the text.
pub const CHOICES: usize = 8;
pub const ADD_MENU: Pixels = px(330.);
pub const FILE_CHIP: Pixels = px(20.);
/// What marks the selected row of a list.
pub const MARKER: Pixels = px(2.);
/// Rows in the list of changed files.
pub const FILE_ROW: Pixels = px(28.);
/// The space and the round corners of a row that lies free in a list.
pub const ROW_SIDE: Pixels = px(6.);
pub const ROW_RADIUS: Pixels = px(7.);

/// The conversation's column, and the round corners in it.
pub const MEASURE: Pixels = px(700.);
/// The least space beside it.
pub const BESIDE: Pixels = px(28.);
/// The marks beside it, one for each question: how thick and how far apart, and how long under the pointer, next to it
/// and so on, down to the length at rest. As many as fit in `MARKS`.
pub const MARK_LINE: Pixels = px(2.);
pub const MARK_STEP: Pixels = px(10.);
pub const MARK_LENGTHS: [Pixels; 5] = [px(26.), px(20.), px(14.), px(10.), px(6.)];
pub const MARKS: Pixels = px(640.);
/// From the edge of the page to the card. The marks need this much free space beside the text.
pub const MARKS_WIDTH: Pixels = px(52.);
/// How long the marks take to fade out where there are more of them.
pub const MARKS_FADE: Pixels = px(40.);
/// The card beside a mark, and the lines in it.
pub const CARD_WIDTH: Pixels = px(320.);
pub const CARD_LINE: Pixels = px(20.);
pub const CARD_RADIUS: Pixels = px(14.);
/// The card below a link: its width, the height of what it says about a pull request, and the state in it.
pub const LINK_CARD_WIDTH: Pixels = px(360.);
pub const LINK_CARD: Pixels = px(124.);
pub const LINK_STATE: Pixels = px(24.);
/// The icon of a site on the card of a link.
pub const SITE_ICON: Pixels = px(16.);
/// In the light and the dark look, like the amber of a context window that fills up.
const AMBER: [u32; 2] = [0xb26a00, 0xe0a030];
const MERGED: [u32; 2] = [0x7a3fd1, 0xb795f5];
/// The most height of a picture in a conversation.
pub const PICTURE: Pixels = px(360.);
/// Each side of a picture that a person sent with a message.
pub const SENT: Pixels = px(96.);
/// The same in the box where a person writes, and the button there that takes it out.
pub const HELD: Pixels = px(56.);
pub const CROSS: Pixels = px(18.);
/// The space above what the person said, and below it. An answer stands closer to its question than to the next one.
pub const BEFORE_YOU: Pixels = px(64.);
pub const AFTER_YOU: Pixels = px(20.);
/// Copy and the time of the turn below an answer with the space above them, and how far its icon stands inside the button.
pub const COPY: Pixels = px(28.);
pub const COPY_SIDE: Pixels = px(4.);
pub const BUBBLE_RADIUS: Pixels = px(18.);
/// One of the steps in an opened line of work.
pub const STEP: Pixels = px(28.);
/// How long the name of its file can get while its folder stands beside it.
pub const STEP_NAME: Pixels = px(280.);
/// The composer's corners share their center with those of its round button: half a button and the space around it.
pub const COMPOSER_RADIUS: Pixels = px(22.);
/// How far the composer lies over what is above it, so that this goes on behind its round corners.
pub const OVERLAP: Pixels = COMPOSER_RADIUS;
/// In Settings: the least a row's text takes before its control goes below it, and a field.
pub const SETTING: Pixels = px(120.);
pub const SETTING_ROW: Pixels = px(60.);
pub const SETTING_TITLE: Pixels = px(30.);
pub const FIELD: Pixels = px(240.);
/// The page Usage is wider than the others: its column, the total at the left of its chart, and the chart with the room for
/// the numbers beside it and for a time below it. All of it still fits in 263 px.
pub const USAGE: Pixels = px(960.);
pub const USAGE_TOTAL: Pixels = px(260.);
pub const TOTAL: Pixels = px(40.);
pub const TOTAL_LINE: Pixels = px(48.);
pub const SUM: Pixels = px(18.);
pub const CHART: Pixels = px(240.);
pub const LEAST_CHART: Pixels = px(360.);
pub const CHART_NAMES: Pixels = px(40.);
pub const CHART_NAME: Pixels = px(80.);
/// Its bar by type, the least that a part of it is wide, and the columns of its table.
pub const KINDS: Pixels = px(10.);
pub const LEAST_KIND: Pixels = px(3.);
pub const KIND: Pixels = px(120.);
pub const PLACE: Pixels = px(24.);
pub const NUMBER: Pixels = px(56.);
/// Input, cache read, cache write and output, in the light and the dark look. Greys, so that nobody has to tell colors
/// apart, and those beside each other differ the most.
const KIND_GREYS: [[u32; 4]; 2] = [[0x6a6a6a, 0x929292, 0x474747, 0x1c1c1c], [0x8e8e8e, 0x676767, 0xb9b9b9, 0xededed]];
/// The button that makes an invite and then copies it, wide enough for each of its labels.
pub const INVITE: Pixels = px(124.);
pub const JOIN: Pixels = px(92.);
/// The two computers that are drawn while there is no team.
pub const DRAWING: Pixels = px(28.);
/// The tabs above the changes, and how wide the soft edge is where more of them are.
pub const TAB: Pixels = px(30.);
pub const TAB_FADE: Pixels = px(24.);
/// How far from the edge of a panel the pointer takes hold of it, as in the kit.
pub const EDGE: Pixels = px(4.);
pub const SEND: Pixels = px(28.);
/// A menu in the composer or on its tray, and how wide it opens.
pub const CHIP: Pixels = px(28.);
pub const MENU: Pixels = px(280.);
pub const SMALL_MENU: Pixels = px(200.);
/// The strengths of a model, and the most that a menu of models is high.
pub const STRENGTHS_MENU: Pixels = px(150.);
pub const MODELS_MENU: Pixels = px(420.);
/// How much of the window a menu can be high.
pub const MENU_SHARE: f32 = 0.6;
/// The menu below the title of a session.
pub const SESSION_MENU: Pixels = px(220.);
/// What the text in the composer needs besides the space the kit gives it, to start where the line below it starts.
pub const TEXT_SIDE: Pixels = px(2.);
/// The least height of the text in the composer: two lines and the space around them.
pub const CLOSED: Pixels = px(52.);
/// Below this width, without the sidebar, the session view shows the conversation or the changes, not both.
pub const NARROW: Pixels = px(720.);
pub const SMALLEST_CONVERSATION: Pixels = px(340.);
/// From this width up a session's state stands in words beside its title.
pub const WITH_STATE: Pixels = px(400.);
/// The same for an agent that is open in the side panel.
pub const WITH_AGENT_STATE: Pixels = px(440.);
/// The ring in the prompt box that shows how full the context window is.
pub const RING: Pixels = px(18.);
/// From these percentages on, a context window that fills up stands out, and one that is almost full.
const FILLS_UP: i64 = 70;
const ALMOST_FULL: i64 = 90;
/// The page about what stands in it: the map of its parts, the least width of one with its name, and the bars.
pub const PARTS_MAP: Pixels = px(96.);
pub const NAMED_TILE: Pixels = px(72.);
pub const GREW: Pixels = px(48.);
/// The parts of `Part::ALL`, in the light and the dark look. Each two beside each other differ also for somebody who does
/// not see every color, and a sign and a name always stand with them. The last two are greys.
const PARTS: [[u32; 9]; 2] = [
    [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xa3a3a3, 0x737373],
    [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0x6e6e6e, 0x9a9a9a],
];
/// The card with the tokens of a session.
pub const TOKENS_CARD: Pixels = px(260.);
/// Where the content of the side panel starts, and the menus that open in it.
pub const PANEL_SIDE: Pixels = px(10.);
pub const MENU_WIDTH: Pixels = px(320.);
pub const MENU_LEAST: Pixels = px(200.);
pub const FINDER_HEIGHT: Pixels = px(340.);
/// The list of files beside their lines, and the width that a panel needs to have both.
pub const FILE_LIST: Pixels = px(250.);
pub const WITH_FILE_LIST: Pixels = px(680.);
/// The header of a file is this high, and what the kit leaves free around its content.
pub const FILE_HEADER: Pixels = px(32.);
/// The colored edge of a changed line.
pub const CHANGED_EDGE: Pixels = px(3.);
/// From this width up the names of the compared branches stand beside the menu.
pub const WITH_BRANCHES: Pixels = px(460.);
pub const BRANCHES: Pixels = px(240.);
/// A commit or an agent in a list, and how far the agents it started stand to the right of it.
pub const AGENT_ROW: Pixels = px(32.);
pub const AGENT_INDENT: Pixels = px(24.);
/// From this width up a row also says what kind of agent it is, and its commits.
pub const WITH_KIND: Pixels = px(560.);
/// From this width up there is room for a diff side by side.
pub const SIDE_BY_SIDE: Pixels = px(720.);

/// The strength of a tint, and how far its word is mixed with the color of the text.
const TINT: f32 = 0.12;
const CLOSER: f32 = 0.2;
/// The light behind a red row of a menu.
pub const RED_LIGHT: f32 = 0.1;

/// Soft greys, with blue as the only accent. What red and green mean stands in docs/design.md.
struct Colors {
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

const LIGHT: Colors = Colors {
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

const DARK: Colors = Colors {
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
        let toasts = &mut theme.notification;
        (toasts.placement, toasts.max_items, toasts.width) = (Anchor::BottomRight, 3, TOAST);
        toasts.margins = Edges::all(TOAST_EDGE);
    });
}

/// Switches off what a Mac does to light text on dark: it thickens every letter by about a tenth. Dark text on
/// light, Windows and Linux do not have this. Whoever has set it for the whole computer keeps their choice.
#[cfg(target_os = "macos")]
pub fn thin_letters() {
    use std::ffi::{CStr, c_char, c_void};
    type Ref = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFPreferencesCurrentApplication: Ref;
        fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
        fn CFNumberCreate(allocator: Ref, kind: isize, value: *const c_void) -> Ref;
        fn CFPreferencesCopyAppValue(key: Ref, app: Ref) -> Ref;
        fn CFPreferencesSetAppValue(key: Ref, value: Ref, app: Ref);
        fn CFRelease(object: Ref);
    }
    const NAME: &CStr = c"AppleFontSmoothing";
    const UTF8: u32 = 0x0800_0100;
    const INT32: isize = 3;
    static OFF: i32 = 0;
    // SAFETY: each object is checked for null and released once, and the number is read before the call returns.
    unsafe {
        let key = CFStringCreateWithCString(std::ptr::null(), NAME.as_ptr(), UTF8);
        if key.is_null() {
            return;
        }
        let mut value = CFPreferencesCopyAppValue(key, kCFPreferencesCurrentApplication);
        if value.is_null() {
            value = CFNumberCreate(std::ptr::null(), INT32, (&raw const OFF).cast());
            CFPreferencesSetAppValue(key, value, kCFPreferencesCurrentApplication);
        }
        if !value.is_null() {
            CFRelease(value);
        }
        CFRelease(key);
    }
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
    match full {
        ALMOST_FULL.. => danger(theme),
        FILLS_UP.. => gpui_kit::rgb(AMBER[theme.is_dark() as usize]).into(),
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

/// A mark beside the conversation: under the pointer, for the question in view, or any other.
pub fn mark(theme: &Theme, pointed: bool, here: bool) -> Hsla {
    theme.foreground.opacity(if pointed { 1. } else if here { 0.6 } else { 0.2 })
}

/// Labels and icons in the sidebar.
pub fn label(theme: &Theme) -> Hsla {
    theme.chart_5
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
        let grey = serde_json::from_value(serde_json::json!({ "color": "#4d4d4d" })).ok();
        (syntax.comment, syntax.comment_doc, syntax.link_uri) = (grey, grey, grey);
        (syntax.attribute, syntax.boolean, syntax.constant, syntax.variable_special) = (syntax.type_, syntax.type_, syntax.type_, syntax.type_);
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
            vec![&mut to.accent, &mut to.secondary_hover, &mut to.secondary_active, &mut to.list_active, &mut to.sidebar_accent],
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
        (c.accent, vec![&mut to.ring, &mut to.link, &mut to.link_hover, &mut to.link_active, &mut to.caret, &mut to.list_active_border]),
        (c.filled, vec![&mut to.primary]),
        (c.filled_hover, vec![&mut to.primary_hover, &mut to.primary_active]),
        (c.normal, vec![&mut to.button_secondary]),
        (c.normal_hover, vec![&mut to.button_secondary_hover, &mut to.button_secondary_active]),
        (c.danger_fill, vec![&mut to.button_danger]),
        (c.danger_hover, vec![&mut to.button_danger_hover, &mut to.button_danger_active]),
        (c.on_filled, vec![&mut to.primary_foreground, &mut to.button_primary_foreground, &mut to.button_danger_foreground]),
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
mod tests {
    use super::*;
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
        for (look, c) in [("light", &LIGHT), ("dark", &DARK)] {
            let clear = "#00000000";
            let mut pairs = vec![(c.ink, c.bubble, clear), (c.quiet, c.composer, clear)];
            pairs.extend([c.filled, c.filled_top, c.filled_hover, c.filled_hover_top, c.danger_fill, c.danger_hover].map(|below| (c.on_filled, below, clear)));
            for state in [clear, c.hover] {
                pairs.push((c.label, c.side, state));
                pairs.extend([c.quiet, c.danger, c.added].map(|text| (text, c.raised, state)));
            }
            for state in [clear, c.hover, c.selected] {
                pairs.extend([(c.title, c.side, state), (c.title, c.canvas, state)]);
                pairs.extend([c.canvas, c.tray].iter().flat_map(|below| [c.ink, c.quiet, c.danger, c.added].map(|text| (text, *below, state))));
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
            assert!([c.canvas, c.composer, c.raised].iter().all(|below| contrast(amber, parse(below)) >= 3.), "{look}: the amber ring");
            // The parts of the bar by type, against the page and against each other.
            let greys = KIND_GREYS[(look == "dark") as usize].map(|grey| parse(&format!("#{grey:06x}")));
            for (ix, grey) in greys.iter().enumerate() {
                assert!(contrast(*grey, parse(c.canvas)) >= 3., "{look}: part {ix} on the page");
                assert!(greys[..ix].iter().all(|other| contrast(*grey, *other) >= 1.6), "{look}: part {ix} beside another");
            }
            // The word for a state, on its tint.
            for (color, below) in [c.accent, c.added, c.danger, c.quiet].iter().flat_map(|color| [c.canvas, c.side, c.tray, c.raised, c.composer].map(|below| (*color, below))) {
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
}
