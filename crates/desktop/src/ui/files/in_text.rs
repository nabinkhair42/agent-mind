//! The files and pictures that the text of an answer names.

use super::{Files, Spot, Which, chip, icon, leads, tip};
use crate::theme;
use crate::ui::picture::fit;
use crate::ui::{parts, secret};
use agentmind_desktop::app::shown_path;
use agentmind_desktop::files::{self, Kind, Named};
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// As high as the line, so that a file or a picture moves nothing around it.
pub fn in_line(at: &InlineRenderContext, shown: impl IntoElement) -> Option<InlineElement> {
    Some(InlineElement::new(div().h(at.line_height()).flex().items_center().text_size(at.font_size()).child(shown)))
}

/// `src/cart.rs:42` in a sentence, and a Markdown link to a file.
#[derive(Clone)]
pub struct InFile(pub Entity<Files>);

struct FileNode {
    named: Named,
    /// What a link says in place of the path.
    label: Option<String>,
}

impl MarkdownPlugin for InFile {
    fn name(&self) -> &str {
        "file"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let (named, text) = match node {
            Node::InlineCode(code) => (files::named(&code.value)?, code.value.clone()),
            Node::Link(link) => (files::linked(&link.url)?, node.to_string()),
            _ => return None,
        };
        let same = text.is_empty() || files::named(&text).is_some_and(|said| said.parts().1 == named.parts().1);
        let label = (!same).then(|| text.clone());
        let text = if text.is_empty() { named.path.clone() } else { text };
        Some(MarkdownNode::new("file", FileNode { named, label }).text(text))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        at: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let FileNode { named, label } = node.data()?;
        let (theme, opens) = (cx.theme(), self.0.read(cx).opens(&named.path));
        let shown = shown_path(&named.path);
        // Split the shown path itself: making a name visible changes its length, and the raw one's would cut a letter in two.
        let (folder, name) = shown.split_at(shown.rfind(['/', '\\']).map_or(0, |at| at + 1));
        let name = div().min_w_0().truncate().text_color(theme.foreground).child(label.clone().unwrap_or(name.into()));
        // A long folder is cut before the name of the file.
        let folder = (label.is_none() && !folder.is_empty())
            .then(|| div().min_w_0().flex_shrink(1000.).truncate().child(folder.to_string()));
        let line = named.line.filter(|_| label.is_none()).map(|line| div().flex_none().child(format!(":{line}")));
        let whole = named.line.map_or(shown.clone(), |line| format!("{shown}:{line}"));
        let chip = chip("file", icon(Some(named.kind)), cx)
            // Words are no code.
            .when(label.is_some(), |d| d.font_family(theme.font_family.clone()).text_size(theme::BODY))
            .role(Role::Link)
            .aria_label(whole)
            .child(h_flex().min_w_0().children(folder).child(name).children(line))
            .when(opens, |d| d.cursor_pointer().hover(|d| d.bg(theme.sidebar_accent.blend(theme.list_hover))));
        in_line(at, leads(&self.0, named.path.clone(), named.line, chip, cx).test_support())
    }
}

/// A picture that the agent wrote into its text: alone in a paragraph, where it is shown, or inside a sentence.
#[derive(Clone)]
pub struct InPicture {
    pub files: Entity<Files>,
    pub alone: bool,
    /// The message whose text it is, when it is one of a conversation.
    pub spot: Option<Spot>,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct PictureNode {
    pub(super) url: String,
    alt: String,
}

impl PictureNode {
    fn of(node: &Node) -> Option<Self> {
        match node {
            Node::Image(image) => Some(Self { url: image.url.clone(), alt: image.alt.clone() }),
            Node::ImageReference(image) => Some(Self { url: String::new(), alt: image.alt.clone() }),
            Node::Html(html) => Self::of_tag(&html.value),
            _ => None,
        }
    }

    fn of_tag(html: &str) -> Option<Self> {
        let tag = html.trim().strip_prefix("<img")?.strip_suffix('>')?;
        let said = |name: &str| {
            let rest = tag.split_once(&format!(" {name}="))?.1;
            let quote = rest.chars().next().filter(|c| "\"'".contains(*c))?;
            Some(rest[1..].split_once(quote)?.0.to_string())
        };
        (!tag.contains('<'))
            .then(|| Self { url: said("src").unwrap_or_default(), alt: said("alt").unwrap_or_default() })
    }

    /// `![alt](url "title")` at the start of a text, and what stands behind it.
    fn first(text: &str) -> Option<(Self, &str)> {
        let (alt, rest) = text.strip_prefix("![")?.split_once("](")?;
        let (url, rest) = match rest.strip_prefix('<') {
            Some(rest) => rest.split_once('>')?,
            None => {
                let mut open = 0;
                let end = rest.find(|c: char| {
                    open += i32::from(c == '(') - i32::from(c == ')');
                    open < 0 || c.is_whitespace()
                })?;
                rest.split_at(end)
            }
        };
        let title = rest.trim_start();
        let rest = match title.chars().next().filter(|c| "\"'".contains(*c)) {
            Some(quote) => title[1..].split_once(quote)?.1.trim_start(),
            None => title,
        };
        Some((Self { url: url.into(), alt: alt.into() }, rest.strip_prefix(')')?))
    }

    pub(super) fn name(&self) -> String {
        let last =
            || self.url.split(['?', '#']).next().unwrap_or_default().rsplit(['/', '\\']).next().unwrap_or_default();
        let name = if self.alt.trim().is_empty() { last() } else { &self.alt };
        if name.is_empty() { "Picture".into() } else { shown_path(name) }
    }

    /// In place of a picture that is not shown.
    fn chip(&self, cx: &App) -> Stateful<Div> {
        let (url, web) = (self.url.clone(), crate::ui::links::is_web(&self.url));
        let chip = chip("picture", Icon::new(assets::IconName::Image), cx)
            .role(Role::Image)
            .aria_label(self.name())
            .child(div().min_w_0().child(secret::line("alt", &self.name(), cx)));
        let chip = chip.when(!url.is_empty(), |d| {
            d.tooltip(tip(shown_path(&url), move |_| {
                if web { "Not loaded. Open it in the browser" } else { "Not shown: it is not there, or cannot be read" }
                    .into()
            }))
        });
        chip.when(web, |d| parts::reached(d, cx).cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
    }

    fn show(&self, files: &Entity<Files>, spot: Option<&Spot>, cx: &mut App) -> AnyElement {
        let Some((size, image)) = files.update(cx, |files, cx| files.picture(&self.url, cx)) else {
            return div().flex().child(self.chip(cx)).into_any_element();
        };
        let fits = fit(size, Size { width: theme::MEASURE, height: theme::PICTURE });
        let name = SharedString::from(self.name());
        let place = div()
            .id(ElementId::Name(self.url.clone().into()))
            .role(Role::Image)
            .aria_label(name.clone())
            .rounded(theme::SURFACE_RADIUS)
            .test_support();
        let Some(image) = image else { return frame(fits, place.bg(cx.theme().muted)) };
        let Some(shot) = files.read(cx).shot(&self.url, name) else { return frame(fits, place) };
        let shot = match spot {
            Some(spot) => shot.among(spot, Which::Named(spot.message, self.url.clone())),
            None => shot,
        };
        let larger = shot.clone();
        let place = parts::reached(place, cx).cursor_pointer();
        let place = shot.menu(place.on_click(move |_, window, cx| larger.enlarge(window, cx)), None);
        frame(fits, place.child(img(image).size_full().rounded(theme::SURFACE_RADIUS)))
    }
}

/// The pictures that a text shows, as `InPicture` finds them: those that stand alone in a paragraph, and no address of the
/// network.
// shortcut: it knows paragraphs, lists, quotes and code between fences and no other Markdown, take the kit's own reader when
// it can be asked without drawing.
pub(super) fn in_words(words: &str) -> Vec<PictureNode> {
    let alone = |paragraph: &str| {
        let (mut found, mut rest) = (Vec::new(), paragraph.trim());
        if let Some(tag) = PictureNode::of_tag(rest) {
            return vec![tag];
        }
        while !rest.is_empty() {
            let Some((picture, more)) = PictureNode::first(rest) else { return Vec::new() };
            found.push(picture);
            rest = more.trim_start();
        }
        found
    };
    let (mut all, mut paragraph, mut fence) = (Vec::new(), String::new(), None);
    for line in words.lines().chain([""]) {
        let line = line.trim_start_matches(|c: char| c == '>' || c.is_whitespace());
        let mark = ["```", "~~~"].into_iter().find(|mark| line.starts_with(mark));
        if fence.is_some() {
            fence = fence.filter(|_| mark != fence);
            continue;
        }
        let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let item = ["- ", "* ", "+ "].iter().find_map(|sign| line.strip_prefix(sign));
        let item = item.or_else(|| number.strip_prefix(". ").filter(|_| number.len() < line.len()));
        if mark.is_some() || item.is_some() || line.is_empty() {
            all.extend(alone(&std::mem::take(&mut paragraph)));
        }
        fence = mark;
        if mark.is_none() {
            paragraph.push_str(item.unwrap_or(line));
            paragraph.push('\n');
        }
    }
    // The kind that cannot be shown stays a chip.
    let shows = |picture: &PictureNode| {
        files::linked(&picture.url).is_some_and(|named| named.kind == Kind::Picture && !named.path.ends_with(".svg"))
    };
    all.retain(shows);
    all
}

/// As large as the picture, and in its shape where the text is narrower. In one box alone, the height would be that of the full width.
pub(super) fn frame(fits: Size<Pixels>, place: impl Styled + IntoElement) -> AnyElement {
    div().w_full().max_w(fits.width).child(place.w_full().aspect_ratio(fits.width / fits.height)).into_any_element()
}

impl MarkdownPlugin for InPicture {
    fn is_block(&self) -> bool {
        self.alone
    }

    fn name(&self) -> &str {
        if self.alone { "picture" } else { "picture-in-line" }
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let found = match node {
            Node::Paragraph(paragraph) if self.alone => {
                let blank = |node: &&Node| {
                    matches!(node, Node::Break(_)) || matches!(node, Node::Text(text) if text.value.trim().is_empty())
                };
                paragraph
                    .children
                    .iter()
                    .filter(|node| !blank(node))
                    .map(PictureNode::of)
                    .collect::<Option<Vec<_>>>()?
            }
            node => vec![PictureNode::of(node)?],
        };
        let source = cx.node_source(node).unwrap_or_default().to_string();
        let label = found.iter().map(PictureNode::name).collect::<Vec<_>>().join(", ");
        (!found.is_empty())
            .then(|| MarkdownNode::new(self.name().to_string(), found).text(source).accessibility_label(label))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let found = node.data::<Vec<PictureNode>>().cloned().unwrap_or_default();
        v_flex()
            .w_full()
            .items_start()
            .gap(theme::CLOSE)
            .children(found.iter().map(|picture| picture.show(&self.files, self.spot.as_ref(), cx)).collect::<Vec<_>>())
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        at: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        in_line(at, node.data::<Vec<PictureNode>>()?.first()?.chip(cx))
    }
}
