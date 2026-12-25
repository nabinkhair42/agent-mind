//! What Search and the list above the box have in common, after Tallwatch's command list: rows of one height on a raised card,
//! one of them lit, their details at the right end, and below the card the keys that work.

use super::{icons, now, panel, secret};
use crate::theme;
use agentmind_desktop::graph::{Hit, Session};
use agentmind_desktop::kept::Kept;
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;

/// A raised card. Its edge is see-through, as in Tallwatch, so it also shows on the raised grey of the dark look.
pub fn card(cx: &App) -> Div {
    panel::surface(cx).border_1().border_color(cx.theme().sidebar_accent)
}

/// The words above a group of rows.
pub fn heading(words: impl Into<SharedString>, cx: &App) -> Div {
    let heading = h_flex().w_full().h(theme::PALETTE_HEADING).px(theme::CLOSE).pt(theme::CLOSE).pb(theme::TIGHT);
    heading.text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(div().min_w_0().truncate().child(words.into()))
}

/// One row: its icon, its words, and quiet details at the right end. Of these the first is cut when it is long, never the
/// last one.
pub fn row(id: (&'static str, usize), lit: bool, icon: AnyElement, words: AnyElement, beside: Option<(AnyElement, String)>, cx: &App) -> Stateful<Div> {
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
            let beside = h_flex().flex_none().max_w(relative(0.4)).text_size(theme::SMALL).text_color(theme.muted_foreground);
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
    let strong = HighlightStyle { font_weight: Some(FontWeight::BOLD), color: Some(cx.theme().foreground), ..Default::default() };
    div().truncate().child(StyledText::new(name.to_string()).with_highlights(marks.into_iter().map(|mark| (mark, strong)))).into_any_element()
}

/// The words that matched arrive between \u{2} and \u{3}.
pub fn found(text: &str, cx: &App) -> AnyElement {
    let (mut plain, mut marks, mut start) = (String::new(), Vec::new(), 0);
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
    let theme = cx.theme();
    let key = |face: AnyElement| {
        let key = h_flex().flex_none().h(theme::KEY).min_w(theme::KEY).px(theme::TIGHT).justify_center().rounded(theme::SMALL_RADIUS);
        key.border_1().border_color(theme.sidebar_accent).bg(theme.popover).font_weight(FontWeight::MEDIUM).when(!theme.is_dark(), |d| d.shadow_xs()).child(face)
    };
    let arrow = |icon: Icon| key(icon.with_size(theme::MARK).into_any_element());
    let hint = |keys: Vec<Div>, does: &'static str| h_flex().flex_none().gap(theme::TIGHT).children(keys).child(does);
    h_flex()
        .flex_none()
        .h(theme::PALETTE_KEYS)
        .px(theme::PALETTE_ICON_GAP)
        .gap(theme::APART)
        .text_size(theme::SMALL)
        .text_color(theme.muted_foreground)
        .child(hint(vec![key("Esc".into_any_element())], "Close"))
        .child(div().id("searching").role(Role::Status).flex_1().min_w_0().truncate().text_center().children(goes_on))
        .child(hint(vec![arrow(Icon::new(IconName::ArrowUp)), arrow(Icon::new(IconName::ArrowDown))], "Navigate"))
        .child(hint(vec![arrow(Icon::new(Lucide::CornerDownLeft))], "Select"))
}
