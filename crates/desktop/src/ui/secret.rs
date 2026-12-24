//! The bar that is drawn in place of a secret. It never holds the secret: that was removed long before.

use crate::theme;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide, DiffSpanHighlight};
use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node};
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

/// "secret removed: Slack token" as a sentence.
fn describe(name: &str) -> String {
    name.replacen("secret", "Secret", 1)
}

/// `id` keeps the tooltip of one bar apart from the next one's.
fn bar(id: (&'static str, usize), name: &str, cx: &App) -> Stateful<Div> {
    let (name, color) = (SharedString::from(describe(name)), theme::secret(cx.theme()));
    // The soft edge is a shadow inside the line's own height, so the lines around it do not move.
    let soft = BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(3.), spread_radius: px(1.), inset: false };
    div()
        .id(id)
        .role(Role::Image)
        .aria_label(name.clone())
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .flex_none()
        .px(theme::TIGHT)
        .child(div().w(theme::SECRET_WIDTH).h(theme::SECRET_HEIGHT).rounded(theme::SMALL_RADIUS).bg(color).shadow(vec![soft]))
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
    let faded = fades(ends, room).into_iter().map(|(at, fade)| (at, HighlightStyle { fade_out: Some(fade), ..Default::default() }));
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
    if markers(text).is_empty() { div().min_w_0().line_clamp(most).text_ellipsis().child(SharedString::from(text)).into_any_element() } else { line(id, text, cx) }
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
    let (mut out, mut fenced, mut code, mut before) = (String::with_capacity(body.len()), false, 0, ' ');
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
                code = if code == 0 { ticks } else if code == ticks { 0 } else { code };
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
            .p(theme::NEAR)
            .rounded(theme::RADIUS)
            .bg(cx.theme().muted)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size);
        for (ix, text) in node.as_text().lines().enumerate() {
            lines = lines.child(div().id(ix).h(theme::CODE_LINE).child(line("secret", text, cx)));
        }
        lines
    }

    fn render_inline(&self, node: &MarkdownNode, at: &InlineRenderContext, _: &mut Window, cx: &mut App) -> Option<InlineElement> {
        let text = node.as_text();
        let code = matches!(self, Self::InlineCode);
        let shown = div()
            .h(at.line_height())
            .flex()
            .items_center()
            .text_size(at.font_size())
            .when(code, |d| {
                d.px(theme::TIGHT)
                    .rounded(theme::SMALL_RADIUS)
                    .bg(cx.theme().sidebar_accent)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(cx.theme().mono_font_size)
            })
            .child(line("secret", text, cx));
        Some(InlineElement::new(shown))
    }
}

/// What a diff has in place of a marker. As wide as the bar behind it, and lower, so that nothing of it is seen.
const IN_CODE: &str = "••••••••";

/// The secrets in one line of a diff.
#[derive(Clone, PartialEq, Debug)]
pub struct Cover {
    pub at: DiffLinePosition,
    changed: bool,
    /// Where each is, the text before it as it is drawn, and what it was.
    secrets: Vec<(Range<usize>, SharedString, SharedString)>,
}

/// Makes the markers in a diff as short as their bars, and says where they are.
pub fn in_diff(path: &str, diff: &str) -> (String, Vec<Cover>) {
    if !diff.contains("[secret removed") {
        return (diff.into(), Vec::new());
    }
    let (mut out, mut from) = (String::with_capacity(diff.len()), 0);
    for (at, _) in markers(diff) {
        out += &diff[from..at.start];
        out += IN_CODE;
        from = at.end;
    }
    out += &diff[from..];
    let mut covers = Vec::new();
    for (mark, line, old, new) in crate::changes_view::lines(diff) {
        let found = markers(line);
        if found.is_empty() {
            continue;
        }
        let (mut before, mut from, mut secrets) = (String::new(), 0, Vec::new());
        for (at, name) in found {
            before += &line[from..at.start];
            secrets.push((before.len()..before.len() + IN_CODE.len(), as_drawn(&before).into(), describe(name).into()));
            before += IN_CODE;
            from = at.end;
        }
        // An unchanged line is there once, but side by side it is drawn twice.
        for (side, number, absent) in [(DiffSide::Original, old, "+"), (DiffSide::Modified, new, "-")] {
            if absent != mark {
                covers.push(Cover { at: DiffLinePosition::new(path.to_string(), side, number), changed: mark != " ", secrets: secrets.clone() });
            }
        }
    }
    (out, covers)
}

/// The kit draws a tab as spaces, up to the next fourth letter.
fn as_drawn(text: &str) -> String {
    let (mut out, mut column) = (String::new(), 0);
    for c in text.chars() {
        let spaces = 4 - column % 4;
        if c == '\t' { out.extend(std::iter::repeat_n(' ', spaces)) } else { out.push(c) }
        column += if c == '\t' { spaces } else { 1 };
    }
    out
}

impl Cover {
    /// Gives the dots the color of the bar behind them. Without `bars` they get a fill with soft ends, for lines that wrap.
    pub fn spans(&self, bars: bool, cx: &App) -> Vec<DiffSpanHighlight> {
        const SOFT: [f32; 8] = [0.3, 0.75, 1., 1., 1., 1., 0.75, 0.3];
        let color = theme::secret(cx.theme());
        // A clear color would leave the dots as they are, so they get the one that their fill has there.
        let tint = if self.at.side() == DiffSide::Original { cx.theme().danger } else { cx.theme().success };
        let behind = if self.changed { cx.theme().title_bar.blend(tint.opacity(0.12)) } else { cx.theme().title_bar };
        let dot = IN_CODE.len() / SOFT.len();
        let one = |at: &Range<usize>| -> Vec<_> {
            if bars {
                let clear = DiffSpanHighlight::new(self.at.clone(), at.clone()).with_background(transparent_black());
                return vec![clear.with_foreground(color)];
            }
            let part = |(ix, strength): (usize, &f32)| {
                let (from, fill) = (at.start + ix * dot, color.opacity(*strength));
                DiffSpanHighlight::new(self.at.clone(), from..from + dot).with_background(fill).with_foreground(behind.blend(fill))
            };
            SOFT.iter().enumerate().map(part).collect()
        };
        self.secrets.iter().flat_map(|(at, ..)| one(at)).collect()
    }

    /// The bars, to be drawn from the place where the line's text starts.
    pub fn bars(&self, size: Pixels, window: &Window, cx: &App) -> Vec<Div> {
        let width = |text: &SharedString| {
            let font = font(cx.theme().mono_font_family.clone());
            let run = TextRun { len: text.len(), font, color: black(), background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(text.clone(), size, &[run], None).width()
        };
        let room = width(&IN_CODE.into());
        let bar = |(ix, (_, before, name)): (usize, &(_, SharedString, SharedString))| {
            let place = div().absolute().top_0().h_full().left(width(before)).w(room).flex().items_center().justify_center();
            place.child(bar(("in-code", ix), name, cx).px_0())
        };
        self.secrets.iter().enumerate().map(bar).collect()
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
            .map(|c| (c.at.side() == DiffSide::Original, c.at.line(), c.secrets.iter().map(|(at, before, _)| (at.clone(), before.to_string())).collect::<Vec<_>>()))
            .collect();
        let same = vec![(2..26, "a ".to_string())];
        let new = vec![(1..25, "    ".to_string()), (28..52, "    •••••••• c ".to_string())];
        assert_eq!(found, [(true, 4, same.clone()), (false, 9, same), (false, 10, new)]);
    }

    #[test]
    fn only_messages_with_a_secret_get_a_definition() {
        assert_eq!(markdown("plain"), "plain");
        let money = "**$3** is not `$HOME`\n```sh\necho $A\n```\n$4";
        assert_eq!(markdown(money), "**\\$3** is not `$HOME`\n```sh\necho $A\n```\n\\$4");
        assert_eq!(markdown("a [secret removed] b [secret removed]"), "[secret removed]: <secret:>\n\na [secret removed] b [secret removed]");
    }
}
