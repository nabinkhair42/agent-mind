//! What Search and the list above the box have in common, after Tallwatch's command list: rows of one height on a raised card,
//! one of them lit, their details at the right end, and below the card the keys that work.

use super::{icons, now, parts, secret};
use crate::theme;
use agentmind_desktop::graph::{Hit, Session};
use agentmind_desktop::kept::Kept;
use agentmind_desktop::mention::{self, File};
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;

/// The words above a group of rows.
pub fn heading(words: impl Into<SharedString>, cx: &App) -> Div {
    let heading = h_flex().w_full().h(theme::PALETTE_HEADING).px(theme::CLOSE).pt(theme::CLOSE).pb(theme::TIGHT);
    heading
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(div().min_w_0().truncate().child(words.into()))
}

/// What a row says.
pub struct Says {
    pub icon: Icon,
    pub name: AnyElement,
    /// Quiet details, and after them how long ago it was.
    pub beside: Option<(AnyElement, String)>,
    /// All of it for a screen reader.
    pub label: String,
}

/// The icon of a file or a folder by its name.
pub fn icon_of(path: &str) -> Icon {
    let code = path.rsplit_once('.').is_some_and(|(_, end)| {
        !matches!(end, "md" | "txt" | "pdf" | "csv" | "png" | "jpg" | "svg") && !end.contains('/')
    });
    Icon::new(if path.ends_with('/') {
        Lucide::Folder
    } else if code {
        Lucide::FileCode
    } else {
        Lucide::File
    })
}

/// What the row of a file says. What fits in the name is marked there, and else in the folder.
pub fn file(file: &File, words: &str, cx: &App) -> Says {
    let ((name_of, folder), words) = (file.parts(), words.trim_end_matches('/'));
    let marks = mention::marks(name_of, words.rsplit('/').next().unwrap_or_default());
    let place = if marks.is_empty() || words.contains('/') {
        mention::marks(folder, words.rsplit_once('/').map_or(words, |(folder, _)| folder))
    } else {
        Vec::new()
    };
    let beside = (!folder.is_empty()).then(|| (name(folder, place, cx), String::new()));
    Says { icon: icon_of(&file.path), name: name(name_of, marks, cx), beside, label: file.path.clone() }
}

/// One row: its icon, its words, and quiet details at the right end. Of these the first is cut when it is long, never the
/// last one.
pub fn row(
    id: (&'static str, usize),
    lit: bool,
    icon: AnyElement,
    words: AnyElement,
    beside: Option<(AnyElement, String)>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    h_flex()
        .id(id)
        .aria_selected(lit)
        .w_full()
        .h(theme::PALETTE_ROW)
        .px(theme::CLOSE)
        .gap(theme::PALETTE_ICON_GAP)
        .rounded(theme::SURFACE_RADIUS - theme::TIGHT)
        .text_size(theme::READING)
        .when(lit, |d| d.bg(theme.sidebar_accent))
        .child(icon)
        .child(div().flex_1().min_w_0().child(words))
        .when_some(beside, |d, (place, ago)| {
            let beside =
                h_flex().flex_none().max_w(relative(0.4)).text_size(theme::SMALL).text_color(theme.muted_foreground);
            // It ends at a whole letter, and what is left of its room belongs before it.
            let ago = (!ago.is_empty()).then(|| div().flex_none().child(format!(" · {ago}")));
            d.child(beside.child(div().min_w_0().truncate().text_right().child(place)).children(ago))
        })
}

/// An icon as the rows have it.
pub fn icon(icon: Icon, cx: &App) -> Icon {
    icon.with_size(theme::ICON).flex_none().text_color(cx.theme().muted_foreground)
}

/// Where a session is and when it last did something, for the right end of its row.
pub fn about(session: &Session, kept: &Kept) -> (String, String) {
    let archived = kept.archived.contains_key(&session.id).then_some("Archived");
    let place = [archived, Some(words::project(&session.project)), words::computer(session)];
    (place.into_iter().flatten().collect::<Vec<_>>().join(" · "), words::ago(session.at, now()))
}

/// Who wrote what a search found, or what it is.
pub fn from<'a>(hit: &Hit, session: &'a Session) -> &'a str {
    match hit.kind.as_str() {
        "user" => words::computer(session).unwrap_or("You"),
        "assistant" => words::speaker(session.agent),
        "commit" => "Commit",
        _ => "File",
    }
}

/// The agent's icon of a session.
pub fn agent(session: &Session, cx: &App) -> Icon {
    icon(icons::agent(session.agent), cx)
}

/// A name with the letters that were typed in it.
pub fn name(name: &str, marks: Vec<Range<usize>>, cx: &App) -> AnyElement {
    if marks.is_empty() || name.contains("[secret") {
        return secret::line("name", name, cx);
    }
    let strong = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        color: Some(cx.theme().foreground),
        ..Default::default()
    };
    div()
        .truncate()
        .child(StyledText::new(name.to_string()).with_highlights(marks.into_iter().map(|mark| (mark, strong))))
        .into_any_element()
}

/// The words that matched arrive between \u{2} and \u{3}.
pub fn found(text: &str, cx: &App) -> AnyElement {
    let mut plain = String::new();
    let mut marks = Vec::new();
    let mut start = 0;
    for c in text.chars() {
        match c {
            '\u{2}' => start = plain.len(),
            '\u{3}' => marks.push(start..plain.len()),
            '\n' | '\r' | '\t' => plain.push(' '),
            _ => plain.push(c),
        }
    }
    name(&plain, marks, cx)
}

/// The line with the keys that work here, and between them what goes on now.
pub fn keys(goes_on: Option<&'static str>, cx: &App) -> Div {
    let key = |name: &str| parts::caps(&Keystroke { key: name.into(), ..Keystroke::default() }, cx);
    let hint = |keys: Vec<Div>, does: &'static str| h_flex().flex_none().gap(theme::TIGHT).children(keys).child(does);
    h_flex()
        .flex_none()
        .h(theme::PALETTE_KEYS)
        .px(theme::PALETTE_ICON_GAP)
        .gap(theme::APART)
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(hint(vec![key("escape")], "Close"))
        .child(div().id("searching").role(Role::Status).flex_1().min_w_0().truncate().text_center().children(goes_on))
        .child(hint(vec![key("up"), key("down")], "Navigate"))
        .child(hint(vec![key("enter")], "Select"))
}
