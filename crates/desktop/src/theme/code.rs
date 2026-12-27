//! The colors of code in a text. The kit has them too, but it prepares a language on the window's thread when its first
//! block is drawn. For Swift that takes a tenth of a second, and for TypeScript three frames.

use gpui_kit::base::text::CodeBlock;
use gpui_kit::base::{TextViewDefaults, input::HighlightStyleResolver};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::component::{ActiveTheme as _, Rope};
use gpui_kit::{App, AppContext as _, Global, HighlightStyle, SharedString};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

/// The languages by the names that texts give them. None for one that is being prepared.
#[derive(Clone, Default)]
struct Languages(Arc<Mutex<HashMap<SharedString, Option<SyntaxHighlighter>>>>);

impl Global for Languages {}

impl Languages {
    fn put(&self, name: SharedString, language: Option<SyntaxHighlighter>) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(name, language);
    }

    /// No colors while its language is not ready. The first block of one asks for it.
    fn colors(
        &self,
        block: &CodeBlock,
        look: &dyn HighlightStyleResolver,
        ask: impl FnOnce(SharedString),
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let Some(name) = block.lang() else { return Vec::new() };
        match self.0.lock().unwrap_or_else(PoisonError::into_inner).get_mut(&name) {
            Some(Some(language)) => {
                let code = block.code();
                language.update(None, &Rope::from_str(&code), None);
                return language.styles(&(0..code.len()), look);
            }
            Some(None) => return Vec::new(),
            None => {}
        }
        self.put(name.clone(), None);
        ask(name);
        Vec::new()
    }
}

/// Takes the place of what the kit does. Call it after each change of the look, because the kit then puts its own back.
pub(super) fn color(cx: &mut App) {
    let languages = cx.default_global::<Languages>().clone();
    let (ask, asked) = async_channel::unbounded::<SharedString>();
    let ready = languages.clone();
    cx.spawn(async move |cx| {
        while let Ok(name) = asked.recv().await {
            let new = name.clone();
            let language = cx.background_spawn(async move { SyntaxHighlighter::new(&new) }).await;
            ready.put(name, Some(language));
            cx.update(|cx| {
                // A block keeps its colors until another function gives them.
                color(cx);
                cx.refresh_windows();
            });
        }
    })
    .detach();
    let look = cx.theme().highlight_theme.clone();
    TextViewDefaults::global(cx)
        .with_code_block_highlighter(move |block| {
            languages.colors(block, look.as_ref(), |name| drop(ask.try_send(name)))
        })
        .install(cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::highlighter::HighlightTheme;

    #[test]
    fn a_language_is_asked_for_once_and_colors_its_code_when_it_is_ready() {
        let (languages, look) = (Languages::default(), HighlightTheme::default_light());
        let block = CodeBlock::from_code("let cents = 5;", Some("rust"));
        let mut asked = Vec::new();
        for _ in 0..2 {
            assert!(languages.colors(&block, look.as_ref(), |name| asked.push(name)).is_empty());
        }
        assert_eq!(asked, ["rust"]);
        languages.put("rust".into(), Some(SyntaxHighlighter::new("rust")));
        let colors = languages.colors(&block, look.as_ref(), |_| panic!("it is there"));
        assert!(colors.iter().any(|(at, style)| *at == (0..3) && style.color.is_some()), "{colors:?}");
    }
}
