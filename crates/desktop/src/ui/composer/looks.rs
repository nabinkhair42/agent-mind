//! How a text looks while it is written: Markdown and code have their colors, and pasted code becomes a block of code.
//! The text itself stays plain.

use agentmind_desktop::paste;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::component::input::{HighlightStyleResolver, Rope, TextDecoration, TextareaState};
use gpui_kit::*;
use std::sync::Arc;

/// Longer texts stay plain. Nobody reads them in the box.
const LONGEST: usize = 100_000;

/// Colors the text again, in the background. Until then the old colors move along with the letters. Dropping the task
/// ends it.
pub fn color(text: &Entity<TextareaState>, cx: &mut App) -> Task<()> {
    let words = text.read(cx).value();
    let theme = cx.theme().highlight_theme.clone();
    let text = text.downgrade();
    // Most messages have no sign of Markdown.
    if words.len() > LONGEST || !words.contains(['#', '*', '_', '`', '~', '>', '[', '<', '-']) {
        let _ = text.update(cx, |text, cx| text.set_decorations(Vec::new(), cx));
        return Task::ready(());
    }
    cx.spawn(async move |cx| {
        let read = words.clone();
        let found = cx.background_spawn(async move { colors(&read, theme) }).await;
        let _ = text.update(cx, |text, cx| {
            if text.value() == words {
                text.set_decorations(found, cx);
            }
        });
    })
}

/// The colors of the theme, but not the one for a whole block of code: the words in it that mean nothing stay plain.
struct Colors(Arc<HighlightTheme>);

impl HighlightStyleResolver for Colors {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        if name == "text.literal" { None } else { self.0.style(name) }
    }
}

fn colors(text: &str, theme: Arc<HighlightTheme>) -> Vec<TextDecoration> {
    let mut highlighter = SyntaxHighlighter::new("markdown");
    highlighter.update(None, &Rope::from_str(text), None);
    let found = highlighter.styles(&(0..text.len()), &Colors(theme)).into_iter();
    found
        .filter(|(range, style)| !range.is_empty() && *style != HighlightStyle::default())
        .map(|(range, style)| TextDecoration::new(range, style))
        .collect()
}

/// Takes pasted code. Says no to everything else, which the box pastes itself.
pub fn paste(text: &Entity<TextareaState>, pasted: &ClipboardItem, window: &mut Window, cx: &mut App) -> bool {
    let Some(pasted) = pasted.text() else { return false };
    text.update(cx, |text, cx| {
        let code = paste::code(&text.value(), text.selected_range(), &pasted);
        code.map(|code| text.replace(code, window, cx)).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::{HighlightTheme, colors};

    #[test]
    fn markdown_and_the_code_in_it_have_colors() {
        let text = "Make **this** faster:\n\n```rust\nfn main() {}\n```\n";
        let found = colors(text, HighlightTheme::default_dark());
        let has = |word: &str| found.iter().any(|one| text[one.range.clone()].contains(word));
        assert!(has("this") && has("fn"), "{found:?}");
        assert!(!has("Make") && !has("{}"), "{found:?}");
    }
}
