//! Every size and space the window uses, and how long its parts take to move.

use gpui_kit::{Pixels, Point, Size, px};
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
/// At most this much of the name of a branch in the header, and of a mode at the prompt box.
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
/// A prompt box narrower than this has only the icon of a mode, and its tray no words that say what a follow-up waits for.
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
/// The most height of a picture in a conversation.
pub const PICTURE: Pixels = px(360.);
/// How much of the picture before and after shows at the edges of the large view, and how strong.
pub const PICTURE_PEEK: Pixels = px(28.);
pub const PEEK_STRENGTH: f32 = 0.2;
/// The place of "66 of 98", and that of it with its two arrows.
pub const PICTURE_COUNT: Pixels = px(72.);
pub const PICTURES_NAV: Pixels = px(180.);
/// A swipe over the trackpad this far goes to the next picture.
pub const SWIPE: Pixels = px(40.);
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
/// A shortcut, with room for why it cannot have some keys.
pub const SHORTCUT_ROW: Pixels = px(44.);
/// The terminal in which a person signs in to an account.
pub const SIGN_IN: Pixels = px(240.);
pub const SETTING_TITLE: Pixels = px(30.);
pub const FIELD: Pixels = px(240.);
/// The page Usage is wider than the others: its column, the total at the left of its chart, and the chart with the room for
/// the numbers beside it and for a time below it. All of it still fits in 263 px.
pub const USAGE: Pixels = px(960.);
pub const USAGE_TOTAL: Pixels = px(260.);
pub const TOTAL: Pixels = px(40.);
pub const TOTAL_LINE: Pixels = px(48.);
pub const SUM: Pixels = px(18.);
pub const SUM_LINE: Pixels = px(28.);
pub const CHART: Pixels = px(240.);
pub const LEAST_CHART: Pixels = px(360.);
pub const CHART_NAMES: Pixels = px(40.);
pub const CHART_NAME: Pixels = px(80.);
/// Its bar by type, the least that a part of it is wide, and the columns of its table.
pub const KINDS: Pixels = px(8.);
pub const LEAST_KIND: Pixels = px(4.);
pub const PLACE: Pixels = px(24.);
pub const NUMBER: Pixels = px(56.);
/// The same for money.
pub const MONEY: Pixels = px(88.);
/// The least width of the card about one subscription.
pub const LEFT_CARD: Pixels = px(260.);
/// The button that makes an invite and then copies it, wide enough for each of its labels.
pub const INVITE: Pixels = px(124.);
pub const JOIN: Pixels = px(92.);
/// The two computers that are drawn while there is no team.
pub const DRAWING: Pixels = px(28.);
/// The tabs above the changes, and how wide the soft edge is where more of them are.
pub const TAB: Pixels = px(30.);
pub const TAB_FADE: Pixels = px(24.);
/// How far what is scrolled away fades at the edge of a list.
pub const SCROLL_FADE: Pixels = px(24.);
/// The list of what can be opened in an empty side panel.
pub const TO_OPEN: Pixels = px(260.);
pub const TO_OPEN_ROW: Pixels = px(40.);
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
/// From this width up the state of an agent that is open in the right panel stands in words beside its title.
pub const WITH_AGENT_STATE: Pixels = px(440.);
/// The ring in the prompt box that shows how full the context window is.
pub const RING: Pixels = px(18.);
/// The page about what stands in it: the map of its parts, the least width of one with its name, and the bars.
pub const PARTS_MAP: Pixels = px(96.);
pub const NAMED_TILE: Pixels = px(72.);
pub const GREW: Pixels = px(48.);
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
