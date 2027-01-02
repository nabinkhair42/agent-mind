use super::rows::Row;
use super::{RunBlock, Transcript};
use crate::theme;
use crate::ui::files::{chip, in_line};
use crate::ui::links::{Rich, on_skill};
use crate::ui::preview::on_rest;
use crate::ui::{OpenSession, icons, parts, runs, secret};
use agentmind_desktop::{mention, ran, talk};
use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::text::markdown_ast::Node;
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewState,
    TextViewStyle,
};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) fn text_of(row: &Row, view: &Entity<Transcript>, cx: &App) -> TextView {
    let (text, state) = match view.read(cx).texts.get(&row.id()) {
        Some(ready) => (TextView::new(&ready.text), Some(ready.text.clone())),
        None => {
            let id = ElementId::from(format!("text-{}-{}", row.id().0, row.id().1));
            (TextView::markdown(id, row.body.clone()), None)
        }
    };
    let text = prose(text, (&row.body, state), view, &view.read(cx).rich, Some(row.key), cx);
    let Some(system) = view.read(cx).runs(row, cx) else { return text };
    let (key, body, view) = (row.key, row.body.clone(), view.clone());
    text.code_block_actions(move |block, window, cx| {
        // One without its end was cut, and half a command can do something else.
        let at = block.span.filter(|at| {
            let written = body.get(at.start..at.end).map(str::trim_end);
            written.is_some_and(|written| written.ends_with("```") || written.ends_with("~~~"))
        });
        let command = block.lang().and_then(|lang| ran::command(&lang, &block.code(), &system));
        let sign = at.zip(command).map(|(at, command)| {
            let (block, view) = ((key, at.start), view.clone());
            let run = {
                let view = view.clone();
                move |cx: &mut App| view.update(cx, |_, cx| cx.emit(RunBlock(block, command.clone())))
            };
            runs::sign(&view.read(cx).shared, block, run, cx)
        });
        corner(block, sign, window, cx)
    })
}

/// The language and Copy lie over the corner of the code under the pointer, and take no line of their own.
fn corner(block: &CodeBlock, sign: Option<(Div, bool)>, window: &Window, cx: &App) -> Div {
    let (sign, stays) = sign.unzip();
    let seen = window.last_input_was_keyboard() || stays == Some(true);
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
        .when(!seen, |d| d.opacity(0.).group_hover("message", |d| d.opacity(1.)))
        .children(block.lang())
        .children(sign)
        .child(Clipboard::new("copy").value(block.code()).accessibility_label("Copy the code"))
}

/// With so few columns the cells of a table always fit when they wrap.
const WRAPS: usize = 4;

/// Of the widest table in a text.
fn columns(body: &str) -> usize {
    let cells = |line: &str| {
        let line = line.trim_matches([' ', '>', '|']);
        let rules = line.contains('-') && line.chars().all(|c| "|-: ".contains(c));
        if rules { line.split('|').count() } else { 0 }
    };
    body.lines().map(cells).max().unwrap_or_default()
}

/// `body` is the source of the text, with its state once that is ready, and `message` the one whose text it is.
pub fn prose(
    text: TextView,
    (body, state): (&SharedString, Option<Entity<TextViewState>>),
    view: &Entity<Transcript>,
    rich: &Rich,
    message: Option<i64>,
    cx: &App,
) -> TextView {
    let theme = cx.theme();
    let mut wide = StyleRefinement::default();
    // Then the kit wraps a long cell only to half of its length, so two of them already leave the frame, and nothing shows
    // that there is more at the side.
    if columns(body) > WRAPS {
        wide.overflow.x = Some(Overflow::Scroll);
    }
    let text = text
        .plugin(InSession(view.clone()))
        .plugin(InSkill(view.clone()))
        .plugin(secret::InMarkdown::Sentence)
        .plugin(secret::InMarkdown::InlineCode)
        .plugin(secret::InMarkdown::Block)
        .selectable(true)
        .style(
            TextViewStyle::default()
                .code_block(StyleRefinement::default().border_0().rounded(theme::SURFACE_RADIUS))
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
        .code_block_actions(|block, window, cx| corner(block, None, window, cx))
        // What an agent wrote must not make this computer fetch anything.
        .image_source(|_| ImageSource::Resource(Resource::Embedded("".into())));
    rich.show(text, (body.clone(), state), view, message.map(|message| view.read(cx).spot(message, cx)))
}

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

struct InSkill(Entity<Transcript>);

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
            .child(div().min_w_0().truncate().text_color(cx.theme().foreground).child(name.clone()));
        // Only one that the list found a `SKILL.md` for opens.
        let file = self.0.read(cx).shared.backend.skill_files().contains(name.as_ref());
        let view = self.0.clone();
        let card = view.read(cx).rich.card.clone();
        let chip = chip.when(file, |d| {
            let open = crate::ui::OpenSkill { name: name.to_string(), task: None, paste: None };
            let (d, view) = (on_skill(d, name.clone(), &view, &card), view.clone());
            d.role(Role::Link)
                .cursor_pointer()
                .hover(|d| d.bg(cx.theme().sidebar_accent.blend(cx.theme().list_hover)))
                .on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(open.clone())))
        });
        in_line(at, chip.test_support())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_columns_of_a_table_are_counted() {
        assert_eq!(columns("| a | b | c |\n|---|:-:|--:|\n| a | b - c | d |"), 3);
        assert_eq!(columns("> a | b\n> --- | ---\n"), 2);
        assert_eq!(columns("|a|b|\n|-|-|\n\n|a|b|c|d|e|\n|-|-|-|-|-|"), 5);
        assert_eq!(columns("Words\n\nand a | sign"), 0);
    }
}
