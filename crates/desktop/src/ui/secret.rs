//! The bar that is drawn in place of a secret. It never holds the secret: that was removed long before.

use crate::changes_view::{self, Line};
use crate::theme;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide, DiffSpanHighlight};
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::component::{ActiveTheme as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;

/// Where the markers are in a text, each with the words that describe it.
fn markers(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find("[secret removed").map(|ix| from + ix) {
        let inside = &text[start + 1..];
        let end = inside.find([']', '\n', '[']).filter(|&ix| inside[ix..].starts_with(']'));
        from = start + 1;
        if let Some(end) = end
            && (end == "secret removed".len() || inside[..end].starts_with("secret removed: "))
        {
            found.push((start..start + end + 2, &inside[..end]));
            from = start + end + 2;
        }
    }
    found
}

/// Whether something was taken out of this text.
pub fn any(text: &str) -> bool {
    !markers(text).is_empty()
}

/// "secret removed: Slack token" as a sentence.
fn describe(name: &str) -> String {
    name.replacen("secret", "Secret", 1)
}

/// `id` keeps the tooltip of one bar apart from the next one's.
fn bar(id: (&'static str, usize), name: &str, cx: &App) -> Stateful<Div> {
    let (name, color) = (SharedString::from(describe(name)), theme::secret(cx.theme()));
    // The soft edge is a shadow inside the line's own height, so the lines around it do not move.
    let soft =
        BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(3.), spread_radius: px(1.), inset: false };
    div()
        .id(id)
        .role(Role::Image)
        .aria_label(name.clone())
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .flex_none()
        .px(theme::TIGHT)
        .child(
            div()
                .w(theme::SECRET_WIDTH)
                .h(theme::SECRET_HEIGHT)
                .rounded(theme::SMALL_RADIUS)
                .bg(color)
                .shadow(vec![soft]),
        )
}

/// One line of plain text, cut at the end when it does not fit.
pub fn line(id: &'static str, text: &str, cx: &App) -> AnyElement {
    let markers = markers(text);
    if markers.is_empty() {
        return div().min_w_0().truncate().child(SharedString::from(text)).into_any_element();
    }
    let mut parts = h_flex().min_w_0().overflow_hidden().whitespace_nowrap();
    let mut from = 0;
    for (ix, (at, name)) in markers.into_iter().enumerate() {
        parts = parts.child(div().flex_none().child(text[from..at.start].to_string()));
        parts = parts.child(bar((id, ix), name, cx));
        from = at.end;
    }
    parts.child(div().min_w_0().truncate().child(text[from..].to_string())).into_any_element()
}

/// One line of plain text in a known width, which fades out when it does not fit. Also says whether it was cut.
pub fn fading(id: &'static str, text: &str, room: Pixels, window: &Window, cx: &App) -> (AnyElement, bool) {
    if !markers(text).is_empty() {
        return (line(id, text, cx), true);
    }
    let text = SharedString::from(text.replace('\n', " "));
    let run = TextRun {
        len: text.len(),
        font: font(cx.theme().font_family.clone()),
        color: cx.theme().foreground,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let drawn = window.text_system().shape_line(text.clone(), theme::BODY, &[run], None);
    if drawn.width() <= room {
        return (div().min_w_0().truncate().child(text).into_any_element(), false);
    }
    // The letters themselves fade, so it works on every grey behind them.
    let ends = text.char_indices().map(|(ix, c)| (ix..ix + c.len_utf8(), drawn.x_for_index(ix + c.len_utf8())));
    let faded = fades(ends, room)
        .into_iter()
        .map(|(at, fade)| (at, HighlightStyle { fade_out: Some(fade), ..Default::default() }));
    let shown = StyledText::new(text.clone()).with_highlights(faded.collect::<Vec<_>>());
    (div().min_w_0().overflow_hidden().whitespace_nowrap().child(shown).into_any_element(), true)
}

/// How much each letter near the end of the room has faded, from where each letter ends.
fn fades(ends: impl Iterator<Item = (Range<usize>, Pixels)>, room: Pixels) -> Vec<(Range<usize>, f32)> {
    let fade = |x: Pixels| ((x - (room - theme::FADE)) / theme::FADE).min(1.);
    ends.map(|(at, x)| (at, fade(x))).filter(|(_, fade)| *fade > 0.).collect()
}

/// The same over a few lines.
// shortcut: text with a secret stays on one line, wrap around the bar if that ever hides something that matters.
pub fn lines(id: &'static str, text: &str, most: usize, cx: &App) -> AnyElement {
    if markers(text).is_empty() {
        div().min_w_0().line_clamp(most).text_ellipsis().child(SharedString::from(text)).into_any_element()
    } else {
        line(id, text, cx)
    }
}

/// All of it, over as many lines as it takes.
pub fn whole(id: &'static str, text: &str, cx: &App) -> AnyElement {
    let found = markers(text);
    if found.is_empty() {
        return div().min_w_0().child(SharedString::from(text)).into_any_element();
    }
    // Word by word, so that a line can also end beside a bar. An empty one as wide as the row ends a paragraph.
    let words = |text: &str| {
        let words = text.split_inclusive([' ', '\n']).flat_map(|word| {
            let end = word.ends_with('\n').then(|| div().w_full());
            std::iter::once(div().child(word.trim_end_matches('\n').to_string())).chain(end)
        });
        words.collect::<Vec<_>>()
    };
    let (mut parts, mut from) = (h_flex().min_w_0().flex_wrap(), 0);
    for (ix, (at, name)) in found.into_iter().enumerate() {
        parts = parts.children(words(&text[from..at.start])).child(bar((id, ix), name, cx));
        from = at.end;
    }
    parts.children(words(&text[from..])).into_any_element()
}

/// Lets Markdown see each marker as an object of its own, by giving it a link definition. Code is not affected by one.
pub fn markdown(body: &str) -> String {
    let body = &plain_dollars(body);
    let mut names: Vec<&str> = markers(body).into_iter().map(|(_, name)| name).collect();
    names.sort_unstable();
    names.dedup();
    let definitions: String = names.iter().map(|name| format!("[{name}]: <secret:>\n")).collect();
    if definitions.is_empty() { body.into() } else { format!("{definitions}\n{body}") }
}

/// The kit takes the text between two dollar signs for a formula, which breaks `**$5**`. A backslash keeps them plain;
/// in code it would show, so code stays as it is.
fn plain_dollars(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut fenced = false;
    let mut code = 0;
    let mut before = ' ';
    for line in body.split_inclusive('\n') {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            fenced = !fenced;
        }
        if fenced || start.starts_with("```") || start.starts_with("~~~") {
            out += line;
            continue;
        }
        let mut ticks = 0;
        for c in line.chars().chain(['\0']) {
            if c != '`' && ticks > 0 {
                // A run of backticks opens code, and one of the same length closes it.
                code = if code == 0 {
                    ticks
                } else if code == ticks {
                    0
                } else {
                    code
                };
                ticks = 0;
            }
            ticks += (c == '`') as usize;
            if c == '$' && code == 0 && before != '\\' {
                out.push('\\');
            }
            if c != '\0' {
                out.push(c);
                before = c;
            }
        }
        if start.is_empty() {
            code = 0;
        }
    }
    out
}

/// Draws the markers in a message: in its sentences, in `inline code`, and in blocks of code.
#[derive(Clone, Copy)]
pub enum InMarkdown {
    Sentence,
    InlineCode,
    Block,
}

impl MarkdownPlugin for InMarkdown {
    fn is_block(&self) -> bool {
        matches!(self, Self::Block)
    }

    fn name(&self) -> &str {
        match self {
            Self::Sentence => "secret",
            Self::InlineCode => "secret-in-code",
            Self::Block => "secret-in-block",
        }
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let text = match (self, node) {
            (Self::Sentence, Node::LinkReference(_)) => cx.node_source(node)?.to_string(),
            (Self::InlineCode, Node::InlineCode(code)) => code.value.clone(),
            (Self::Block, Node::Code(code)) => code.value.clone(),
            _ => return None,
        };
        let found = markers(&text);
        let whole = found.len() == 1 && found[0].0 == (0..text.len());
        if found.is_empty() || (matches!(self, Self::Sentence) && !whole) {
            return None;
        }
        let label = text.replace("[secret", "[Secret");
        Some(MarkdownNode::new(self.name().to_string(), text.clone()).text(text).accessibility_label(label))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut lines = v_flex()
            // The space and the corners that the kit gives a block of code without a secret.
            .px(theme::APART)
            .py(px(14.))
            .rounded(theme::SURFACE_RADIUS)
            .bg(cx.theme().muted)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size);
        for (ix, text) in node.as_text().lines().enumerate() {
            lines = lines.child(div().id(ix).h(theme::CODE_LINE).child(line("secret", text, cx)));
        }
        lines
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        at: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let text = node.as_text();
        let code = matches!(self, Self::InlineCode);
        // The grey is as high as behind other code in a sentence, which is less than the line.
        let shown = h_flex().min_w_0().child(line("secret", text, cx)).when(code, |d| {
            d.h(theme::APART)
                .line_height(theme::APART)
                .px(theme::TIGHT)
                .rounded(px(5.))
                .bg(cx.theme().sidebar_accent)
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(cx.theme().mono_font_size)
        });
        Some(InlineElement::new(div().h(at.line_height()).flex().items_center().text_size(at.font_size()).child(shown)))
    }
}

/// What a diff has in place of a marker. As wide as the bar behind it, and lower, so that nothing of it is seen.
const IN_CODE: &str = "••••••••";

/// Where a secret is in a line of a diff.
#[derive(Clone, PartialEq, Debug)]
struct Secret {
    /// In the file's line.
    at: Range<usize>,
    /// Where it begins in the drawn one.
    drawn: usize,
    /// What it was.
    name: SharedString,
}

/// The secrets in one line of a diff.
#[derive(Clone, PartialEq, Debug)]
pub struct Cover {
    pub at: DiffLinePosition,
    /// The line as it is drawn, with spaces for its tabs.
    line: SharedString,
    secrets: Vec<Secret>,
}

/// Makes the markers in a diff as short as their bars, and says where they are.
pub fn in_diff(path: &str, diff: &str) -> (String, Vec<Cover>) {
    if !diff.contains("[secret removed") {
        return (diff.into(), Vec::new());
    }
    let mut covers = Vec::new();
    for Line { mark, text, old, new } in changes_view::lines(diff) {
        let found = markers(text);
        if found.is_empty() {
            continue;
        }
        let mut short = String::new();
        let mut from = 0;
        let mut secrets = Vec::new();
        for (at, name) in found {
            short += &text[from..at.start];
            secrets.push(Secret {
                at: short.len()..short.len() + IN_CODE.len(),
                drawn: as_drawn(&short).len(),
                name: describe(name).into(),
            });
            short += IN_CODE;
            from = at.end;
        }
        short += &text[from..];
        let line = SharedString::from(as_drawn(&short));
        // An unchanged line is there once, but side by side it is drawn twice.
        let mut cover = |side, number| {
            covers.push(Cover {
                at: DiffLinePosition::new(path.to_string(), side, number),
                line: line.clone(),
                secrets: secrets.clone(),
            })
        };
        if mark != "+" {
            cover(DiffSide::Original, old);
        }
        if mark != "-" {
            cover(DiffSide::Modified, new);
        }
    }
    let (mut out, mut from) = (String::with_capacity(diff.len()), 0);
    for (at, _) in markers(diff) {
        out += &diff[from..at.start];
        out += IN_CODE;
        from = at.end;
    }
    (out + &diff[from..], covers)
}

fn code_run(len: usize, cx: &App) -> TextRun {
    let font = font(cx.theme().mono_font_family.clone());
    TextRun { len, font, color: black(), background_color: None, underline: None, strikethrough: None }
}

/// How many lines a line of code takes in this width.
pub fn wrapped(line: &str, size: Pixels, wrap: Pixels, window: &Window, cx: &App) -> usize {
    let line = as_drawn(line);
    let run = code_run(line.len(), cx);
    let lines = window.text_system().shape_text(line.into(), size, &[run], Some(wrap), None);
    lines.ok().and_then(|lines| Some(lines.first()?.wrap_boundaries().len())).unwrap_or(0) + 1
}

/// The kit draws a tab as spaces, up to the next fourth letter.
fn as_drawn(text: &str) -> String {
    let (mut out, mut column) = (String::new(), 0);
    for c in text.chars() {
        let spaces = 4 - column % 4;
        if c == '\t' {
            out.extend(std::iter::repeat_n(' ', spaces))
        } else {
            out.push(c)
        }
        column += if c == '\t' { spaces } else { 1 };
    }
    out
}

impl Cover {
    /// Gives the dots the color of the bar behind them. A clear color would leave them as they are.
    pub fn spans(&self, cx: &App) -> impl Iterator<Item = DiffSpanHighlight> {
        let color = theme::secret(cx.theme());
        let span = move |at: &Range<usize>| {
            DiffSpanHighlight::new(self.at.clone(), at.clone())
                .with_background(transparent_black())
                .with_foreground(color)
        };
        self.secrets.iter().map(move |secret| span(&secret.at))
    }

    /// The bars, to be drawn from the place where the line's text starts. `wrap` is the width in which the line wraps.
    pub fn bars(&self, size: Pixels, wrap: Option<Pixels>, window: &Window, cx: &App) -> Vec<Div> {
        let run = |len| code_run(len, cx);
        let room = window.text_system().shape_line(IN_CODE.into(), size, &[run(IN_CODE.len())], None).width();
        let dots = IN_CODE.chars().count() as f32;
        // The height that the kit gives a line of code.
        let height = size * 1.6;
        let lines = window
            .text_system()
            .shape_text(self.line.clone(), size, &[run(self.line.len())], wrap, None)
            .unwrap_or_default();
        let bar = |(ix, Secret { drawn, name, .. }): (usize, &Secret)| {
            // Where a line wraps right before the dots, only their own place says that they are on the next one.
            let first = lines.first()?.position_for_index(drawn + IN_CODE.len() / dots as usize, height)?;
            let place = div()
                .absolute()
                .top(first.y)
                .h(height)
                .left(first.x - room / dots)
                .w(room)
                .flex()
                .items_center()
                .justify_center();
            Some(place.child(bar(("in-code", ix), name, cx).px_0()))
        };
        self.secrets.iter().enumerate().filter_map(bar).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn markers_are_found_with_and_without_their_kind() {
        let text = "a [secret removed: Slack token] b [secret removed] c [secret removed, d [secret removed: x\n]";
        let found: Vec<_> = markers(text).into_iter().map(|(at, name)| (&text[at], name)).collect();
        assert_eq!(
            found,
            [("[secret removed: Slack token]", "secret removed: Slack token"), ("[secret removed]", "secret removed")]
        );
    }

    #[test]
    fn a_title_fades_only_at_its_end() {
        let ends = (0..8).map(|ix| (ix..ix + 1, px(10. * (ix + 1) as f32)));
        let found = fades(ends, px(64.));
        assert_eq!(found.iter().map(|(at, _)| at.start).collect::<Vec<_>>(), [4, 5, 6, 7]);
        assert!(found.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        assert_eq!(found.last().unwrap().1, 1.);
    }

    #[test]
    fn secrets_in_a_diff_are_covered_on_the_right_lines() {
        let diff = "--- a/x\n+++ b/x\n@@ -4,2 +9,3 @@ f\n a [secret removed]\n-b\n+\t[secret removed: Slack token] c [secret removed]\n";
        let (text, covers) = in_diff("x", diff);
        assert_eq!(text, "--- a/x\n+++ b/x\n@@ -4,2 +9,3 @@ f\n a ••••••••\n-b\n+\t•••••••• c ••••••••\n");
        let found: Vec<_> = covers
            .iter()
            .map(|c| {
                (
                    c.at.side() == DiffSide::Original,
                    c.at.line(),
                    c.line.to_string(),
                    c.secrets.iter().map(|secret| (secret.at.clone(), secret.drawn)).collect::<Vec<_>>(),
                )
            })
            .collect();
        let same = ("a ••••••••".to_string(), vec![(2..26, 2)]);
        let new = ("    •••••••• c ••••••••".to_string(), vec![(1..25, 4), (28..52, 31)]);
        assert_eq!(
            found,
            [(true, 4, same.0.clone(), same.1.clone()), (false, 9, same.0, same.1), (false, 10, new.0, new.1)]
        );
    }

    #[test]
    fn only_messages_with_a_secret_get_a_definition() {
        assert_eq!(markdown("plain"), "plain");
        let money = "**$3** is not `$HOME`\n```sh\necho $A\n```\n$4";
        assert_eq!(markdown(money), "**\\$3** is not `$HOME`\n```sh\necho $A\n```\n\\$4");
        assert_eq!(
            markdown("a [secret removed] b [secret removed]"),
            "[secret removed]: <secret:>\n\na [secret removed] b [secret removed]"
        );
    }
}
