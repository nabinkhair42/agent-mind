//! The terminals of one session, or of a new task. Each has a tab once there is more than one, and what holds for one holds for each.

use super::{Ended, Environment, Terminal};
use crate::theme;
use crate::ui::{parts, still};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;

struct One {
    /// It keeps this number while others close.
    number: usize,
    terminal: Entity<Terminal>,
    _ended: Subscription,
}

pub struct Terminals {
    pub folder: PathBuf,
    pub more: Environment,
    /// Empty once the last one has ended.
    all: Vec<One>,
    open: usize,
    /// The one with the keyboard has ended, so the next one gets it.
    left: Option<FocusHandle>,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

/// Tells when the last one has ended.
impl EventEmitter<Ended> for Terminals {}

impl Focusable for Terminals {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.all.get(self.open).map_or(self.focus.clone(), |one| one.terminal.focus_handle(cx))
    }
}

impl Terminals {
    pub fn new(folder: PathBuf, more: Environment, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            folder,
            more,
            all: Vec::new(),
            open: 0,
            left: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        };
        this.add(cx);
        this
    }

    pub fn ended(&self) -> bool {
        self.all.is_empty()
    }

    /// One more, which is the open one then.
    pub fn add(&mut self, cx: &mut Context<Self>) -> Entity<Terminal> {
        let number = (1..).find(|n| self.all.iter().all(|one| one.number != *n)).expect("there is always one more");
        let terminal = cx.new(|cx| Terminal::new(self.folder.clone(), self.more.clone(), cx));
        let ended = cx.subscribe(&terminal, |this, terminal, _: &Ended, cx| this.remove(&terminal, cx));
        self.all.push(One { number, terminal: terminal.clone(), _ended: ended });
        self.show(self.all.len() - 1, cx);
        terminal
    }

    /// The open one.
    pub fn front(&self) -> Option<Entity<Terminal>> {
        self.all.get(self.open).map(|one| one.terminal.clone())
    }

    fn show(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.open = ix;
        self.scroll.scroll_to_item(ix);
        cx.notify();
    }

    fn remove(&mut self, terminal: &Entity<Terminal>, cx: &mut Context<Self>) {
        let Some(ix) = self.all.iter().position(|one| one.terminal == *terminal) else { return };
        if ix == self.open {
            self.left = Some(terminal.focus_handle(cx));
        }
        self.all.remove(ix);
        if self.all.is_empty() {
            cx.emit(Ended);
        }
        let open = if ix < self.open { self.open - 1 } else { self.open.min(self.all.len().saturating_sub(1)) };
        self.show(open, cx);
    }

    /// Ends all of them and what runs in them.
    pub fn end(&mut self, cx: &mut Context<Self>) {
        for one in std::mem::take(&mut self.all) {
            one.terminal.update(cx, |terminal, cx| terminal.end(cx));
        }
        cx.emit(Ended);
        cx.notify();
    }

    fn tab(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let (one, here, theme) = (&self.all[ix], ix == self.open, cx.theme());
        let name = SharedString::from(format!("Terminal {}", one.number));
        let button = parts::small(Button::new(("terminal", one.number)))
            .ghost()
            .pl(theme::CLOSE)
            .pr(theme::SMALL_BUTTON)
            .role(Role::Tab)
            .aria_selected(here)
            .accessibility_label(name.clone())
            .when(here, |b| b.bg(theme.sidebar_accent))
            .child(
                div().text_size(theme::BODY).when(!here, |d| d.text_color(theme.muted_foreground)).child(name.clone()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show(ix, cx);
                this.focus_handle(cx).focus(window, cx);
            }));
        let terminal = one.terminal.clone();
        let close = parts::icon(("close-terminal", one.number), IconName::Close, format!("Close {name}"))
            .icon(Icon::new(IconName::Close).with_size(theme::MARK).text_color(theme.muted_foreground))
            .size(theme::APART)
            .rounded(theme::SMALL_RADIUS)
            .on_click(move |_, _, cx| terminal.update(cx, |terminal, cx| terminal.end(cx)));
        let aside = (theme::SMALL_BUTTON - theme::APART) / 2.;
        div().relative().flex_none().child(button).child(div().absolute().top(aside).right(aside).child(close))
    }
}

impl Render for Terminals {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.left.take().is_some_and(|left| left.is_focused(window)) && !self.all.is_empty() {
            let next = self.focus_handle(cx);
            window.on_next_frame(move |window, cx| next.focus(window, cx));
        }
        let tabs = (self.all.len() > 1).then(|| {
            h_flex()
                .id("terminals")
                .role(Role::TabList)
                .aria_label("Terminals")
                .flex_none()
                .gap(theme::TIGHT)
                .px(theme::CLOSE)
                .pt(theme::TIGHT)
                .overflow_x_scroll()
                .track_scroll(&self.scroll)
                .children((0..self.all.len()).map(|ix| self.tab(ix, cx)).collect::<Vec<_>>())
        });
        let open = self.front().map(|terminal| still(&terminal, window));
        v_flex().size_full().children(tabs).child(div().flex_1().min_h_0().children(open))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    #[gpui_kit::test]
    fn a_closed_terminal_leaves_the_others_and_the_last_one_starts_none(cx: &mut TestAppContext) {
        let (terminals, told) = cx.update(|cx| {
            gpui_kit::init(cx);
            let (terminals, told) =
                (cx.new(|cx| Terminals::new(std::env::temp_dir(), Arc::new(Vec::new), cx)), Rc::new(Cell::new(0)));
            let hears = told.clone();
            cx.subscribe(&terminals, move |_, _: &Ended, _| hears.set(hears.get() + 1)).detach();
            (terminals, told)
        });
        let close = |ix: usize, cx: &mut TestAppContext| {
            let one = terminals.read_with(cx, |terminals, _| terminals.all[ix].terminal.clone());
            one.update(cx, |terminal, cx| terminal.end(cx));
            cx.run_until_parked();
            terminals.read_with(cx, |terminals, _| {
                (terminals.all.iter().map(|one| one.number).collect::<Vec<_>>(), terminals.open)
            })
        };
        terminals.update(cx, |terminals, cx| [terminals.add(cx), terminals.add(cx)]);
        assert_eq!(close(1, cx), (vec![1, 3], 1), "the last one stays open");
        terminals.update(cx, |terminals, cx| terminals.add(cx));
        assert_eq!(close(0, cx), (vec![3, 2], 1), "the free number is taken again");
        assert_eq!(close(1, cx), (vec![3], 0));
        assert_eq!(told.get(), 0);
        assert_eq!(close(0, cx), (vec![], 0));
        assert_eq!((told.get(), terminals.read_with(cx, |terminals, _| terminals.ended())), (1, true));
    }
}
