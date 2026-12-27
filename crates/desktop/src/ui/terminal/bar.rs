//! What the scrollbar of the app has to know about a terminal, which counts in lines from its end.

use super::shell::Ear;
use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions as _, Scroll};
use alacritty_terminal::sync::FairMutex;
use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// A program with a page of its own keeps no lines above it, so then there is nothing to scroll and no bar.
pub struct Lines<T = Ear> {
    pub screen: Arc<FairMutex<Term<T>>>,
    pub place: Rc<Cell<Place>>,
}

/// Where the terminal was drawn last, and how high a line is.
#[derive(Clone, Copy, Default)]
pub struct Place {
    pub page: Bounds<Pixels>,
    pub line: Pixels,
}

impl<T> Clone for Lines<T> {
    fn clone(&self) -> Self {
        Self { screen: self.screen.clone(), place: self.place.clone() }
    }
}

impl<T: EventListener + 'static> ScrollbarHandle for Lines<T> {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.place.get().page
    }

    fn offset(&self) -> Point<Pixels> {
        let screen = self.screen.lock();
        let above = screen.history_size() - screen.grid().display_offset();
        point(px(0.), -self.place.get().line * above as f32)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut screen = self.screen.lock();
        let above = (-offset.y / self.place.get().line).round() as i32;
        let up = screen.history_size() as i32 - above - screen.grid().display_offset() as i32;
        screen.scroll_display(Scroll::Delta(up));
    }

    fn content_size(&self) -> Size<Pixels> {
        let Place { page, line } = self.place.get();
        size(page.size.width, page.size.height + line * self.screen.lock().history_size() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::super::screen::tests::term;
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    fn lines(printed: &str) -> Lines<alacritty_terminal::event::VoidListener> {
        let page = Bounds::new(Point::default(), size(px(100.), px(80.)));
        let place = Rc::new(Cell::new(Place { page, line: px(20.) }));
        Lines { screen: Arc::new(FairMutex::new(term(10, printed))), place }
    }

    #[test]
    fn the_bar_moves_the_lines() {
        // Ten lines, of which four are seen.
        let bar = lines(&(0..10).map(|n| n.to_string()).collect::<Vec<_>>().join("\r\n"));
        assert_eq!((bar.offset().y, bar.content_size().height), (px(-120.), px(200.)));
        bar.set_offset(point(px(0.), px(-45.)));
        assert_eq!((bar.offset().y, bar.screen.lock().grid().display_offset()), (px(-40.), 4));
        bar.set_offset(point(px(0.), px(-500.)));
        assert_eq!(bar.offset().y, px(-120.));
    }

    #[test]
    fn a_page_of_its_own_has_no_bar() {
        let bar = lines("a\r\nb\r\nc\r\nd\r\ne\x1b[?1049h");
        assert_eq!(bar.content_size(), bar.viewport_bounds().size);
    }
}
