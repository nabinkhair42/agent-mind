//! How the words of a message look: Markdown, with links to files and sessions.

use super::Transcript;
use super::rows::Row;
use crate::theme;
use crate::ui::files::{chip, in_line};
use crate::ui::links::Rich;
use crate::ui::preview::on_rest;
use crate::ui::{OpenSession, icons, parts, secret};
use agentmind_desktop::{mention, talk};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::text::markdown_ast::Node;
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewState,
    TextViewStyle,
};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The text of a row, which is ready near the view.
pub(super) fn text_of(row: &Row, view: &Entity<Transcript>, cx: &App) -> TextView {
    let (text, from) = match view.read(cx).texts.get(&row.id()) {
        Some(ready) => (TextView::new(&ready.text), Some((ready.text.clone(), ready.body.clone()))),
        None => {
            let id = ElementId::from(format!("text-{}-{}", row.id().0, row.id().1));
            (TextView::markdown(id, row.body.clone()), None)
        }
    };
    prose(text, from, view, &view.read(cx).rich, Some(row.key), cx)
}

/// Markdown as the conversation shows it. `from` is the state and the source of a text that is ready, and `message` the one
/// whose text it is.
pub fn prose(
    text: TextView,
    from: Option<(Entity<TextViewState>, SharedString)>,
    view: &Entity<Transcript>,
    rich: &Rich,
    message: Option<i64>,
    cx: &App,
) -> TextView {
    let theme = cx.theme();
    let mut wide = StyleRefinement::default();
    // One that is too wide scrolls in itself, after its cells have wrapped.
    wide.overflow.x = Some(Overflow::Scroll);
    let text = text
        .plugin(InSession(view.clone()))
        .plugin(InSkill)
        .plugin(secret::InMarkdown::Sentence)
        .plugin(secret::InMarkdown::InlineCode)
        .plugin(secret::InMarkdown::Block)
        .selectable(true)
        .style(
            TextViewStyle::default()
                .code_block(StyleRefinement::default().border_0().rounded(theme::SURFACE_RADIUS))
                // As in Tallwatch: a quiet frame, the names of the columns on a tint, and one line between the rows.
                .table(
                    wide.font_features(theme::numbers())
                        .border_color(theme.border)
                        .rounded(theme::SURFACE_RADIUS)
                        .bg(transparent_black()),
                )
                .table_head(
                    StyleRefinement::default()
                        .bg(theme.muted)
                        .text_color(theme.muted_foreground)
                        .font_weight(FontWeight::MEDIUM),
                )
                // A short cell beside a long one stands at the first line of that, where the eye reads on.
                .table_cell(
                    StyleRefinement::default()
                        .border_color(transparent_black())
                        .justify_start()
                        .px(theme::NEAR)
                        .py(theme::CLOSE),
                ),
        )
        .inline_code_style(
            StyleRefinement::default()
                .bg(theme.sidebar_accent)
                .rounded(px(5.))
                .px(theme::TIGHT)
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size),
        )
        // The language and Copy lie over the corner of the code under the pointer, and take no line of their own.
        .code_block_actions(|block, window, cx| {
            let keyboard = window.last_input_was_keyboard();
            // Out of the layout, because the kit paints a ground as large as this, also while nothing of it is seen.
            h_flex()
                .absolute()
                .top_0()
                .right_0()
                .whitespace_nowrap()
                .bg(cx.theme().muted)
                .pt(px(6.))
                .pl(theme::CLOSE)
                .gap(theme::TIGHT)
                .font_family(cx.theme().font_family.clone())
                .text_size(theme::SMALL)
                .line_height(theme::CODE_LINE)
                .text_color(cx.theme().muted_foreground)
                .when(!keyboard, |d| d.opacity(0.).group_hover("message", |d| d.opacity(1.)))
                .children(block.lang())
                .child(Clipboard::new("copy").value(block.code()).accessibility_label("Copy the code"))
        })
        // What an agent wrote must not make this computer fetch anything.
        .image_source(|_| ImageSource::Resource(Resource::Embedded("".into())));
    rich.show(text, from, message.map(|message| view.read(cx).spot(message, cx)))
}

/// A session that a person named in a message.
#[derive(Clone)]
struct InSession(Entity<Transcript>);

impl MarkdownPlugin for InSession {
    fn name(&self) -> &str {
        "session"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(link) = node else { return None };
        let id = link.url.strip_prefix(mention::SESSION)?;
        Some(MarkdownNode::new("session", id.to_string()).text(node.to_string()))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        at: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let id = node.data::<String>()?;
        let session = talk::find(&self.0.read(cx).shared.sessions.borrow(), id);
        let title = SharedString::from(node.as_text().to_string());
        let chip = chip("session", icons::agent(session.as_ref().and_then(|s| s.agent)), cx)
            .font_family(cx.theme().font_family.clone())
            .text_size(theme::BODY);
        let chip = chip
            .role(Role::Link)
            .aria_label(title.clone())
            .child(div().min_w_0().truncate().text_color(cx.theme().foreground).child(title));
        let (view, shared) = (self.0.clone(), self.0.read(cx).shared.clone());
        in_line(
            at,
            chip.when_some(session, |d, session| {
                let open = OpenSession { id: session.id.clone(), hit: None };
                parts::reached(on_rest(d, session, shared, false), cx)
                    .cursor_pointer()
                    .hover(|d| d.bg(cx.theme().sidebar_accent.blend(cx.theme().list_hover)))
                    .on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(open.clone())))
            }),
        )
    }
}

struct InSkill;

impl MarkdownPlugin for InSkill {
    fn name(&self) -> &str {
        "skill"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(link) = node else { return None };
        let name = link.url.strip_prefix(mention::SKILL)?;
        Some(MarkdownNode::new("skill", SharedString::from(name.to_string())).text(node.to_string()))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        at: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let name = node.data::<SharedString>()?.clone();
        let chip = chip("skill", Icon::new(assets::IconName::SquareSlash), cx)
            .font_family(cx.theme().font_family.clone())
            .text_size(theme::BODY)
            .aria_label(format!("Skill {name}"))
            .child(div().min_w_0().truncate().text_color(cx.theme().foreground).child(name));
        in_line(at, chip.test_support())
    }
}
