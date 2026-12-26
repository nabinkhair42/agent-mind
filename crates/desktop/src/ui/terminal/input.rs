//! Letters that are typed, also by an input method, on their way to the shell.

use super::Terminal;
use gpui_kit::*;
use std::ops::Range;

pub struct Typing {
    pub terminal: Entity<Terminal>,
    pub cursor: Option<Bounds<Pixels>>,
}

impl InputHandler for Typing {
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut App) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let length = self.terminal.read(cx).composing.encode_utf16().count();
        (length > 0).then_some(0..length)
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut App) {
        self.terminal.update(cx, |terminal, cx| {
            terminal.composing.clear();
            terminal.send(text.as_bytes().to_vec(), cx);
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) {
        self.terminal.update(cx, |terminal, cx| {
            terminal.composing = text.into();
            cx.notify();
        });
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut App) {
        self.terminal.update(cx, |terminal, cx| {
            terminal.composing.clear();
            cx.notify();
        });
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut App) {
        if let Some(text) = item.text() {
            self.terminal.update(cx, |terminal, cx| terminal.send(super::keys::pasted(&text, terminal.mode()), cx));
        }
    }

    fn bounds_for_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        self.cursor
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut App) -> Option<usize> {
        None
    }

    /// A key that is held repeats, as in every terminal.
    fn apple_press_and_hold_enabled(&mut self) -> bool {
        false
    }
}
