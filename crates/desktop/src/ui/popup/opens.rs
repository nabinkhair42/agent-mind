use super::{INSET, Menu, Row, Rows};
use crate::theme;
use gpui_kit::base::{POPUP_PRIORITY, layer_priority};
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

type Told = Rc<dyn Fn(bool, &mut Window, &mut App)>;

pub struct Opener {
    pub(super) button: FocusHandle,
    /// Gets the keyboard from a closed menu, in place of the button.
    back: Option<FocusHandle>,
    open: Option<(Entity<Menu>, Subscription)>,
}

impl Opener {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { button: cx.focus_handle(), back: None, open: None }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    fn show(this: &Entity<Self>, menu: Option<Entity<Menu>>, told: Option<Told>, window: &mut Window, cx: &mut App) {
        if let Some(told) = &told {
            told(menu.is_some(), window, cx);
        }
        this.update(cx, |this, cx| {
            this.open = menu.map(|menu| {
                let closes = cx.subscribe_in(&menu, window, move |this, menu, _: &DismissEvent, window, cx| {
                    this.open = None;
                    if menu.read(cx).focus.contains_focused(window, cx) {
                        this.back.as_ref().unwrap_or(&this.button).focus(window, cx);
                    }
                    if let Some(told) = &told {
                        told(false, window, cx);
                    }
                    cx.notify();
                });
                (menu, closes)
            });
            cx.notify();
        });
    }
}

#[derive(IntoElement)]
pub struct Opens<T: 'static> {
    id: ElementId,
    name: &'static str,
    owner: Entity<T>,
    rows: Rows<T>,
    button: Button,
    opener: Option<Entity<Opener>>,
    focus: Option<FocusHandle>,
    back: Option<FocusHandle>,
    anchor: Anchor,
    aside: Pixels,
    wide: [Pixels; 2],
    told: Option<Told>,
}

impl<T: 'static> Opens<T> {
    pub fn new(
        id: impl Into<ElementId>,
        name: &'static str,
        owner: &Entity<T>,
        rows: impl Fn(&Entity<T>, &mut App) -> Vec<Row> + 'static,
        button: Button,
    ) -> Self {
        Self {
            id: id.into(),
            name,
            owner: owner.clone(),
            rows: Rc::new(rows),
            button,
            opener: None,
            focus: None,
            back: None,
            anchor: Anchor::TopLeft,
            aside: px(0.),
            wide: [theme::SMALL_MENU, theme::MENU],
            told: None,
        }
    }

    pub fn opener(self, opener: &Entity<Opener>) -> Self {
        Self { opener: Some(opener.clone()), ..self }
    }

    /// The button's own, for somebody who gives it the keyboard.
    pub fn focus(self, focus: &FocusHandle) -> Self {
        Self { focus: Some(focus.clone()), ..self }
    }

    /// Where the keyboard goes when the menu closes, when not to the button.
    pub fn back(self, back: Option<FocusHandle>) -> Self {
        Self { back, ..self }
    }

    /// The corner that the menu shares with the button.
    pub fn anchor(self, anchor: Anchor) -> Self {
        Self { anchor, ..self }
    }

    /// The icons in the menu stand in one line with the one on the button.
    pub fn aside(self) -> Self {
        Self { aside: INSET, ..self }
    }

    pub fn wide(self, least: Pixels, most: Pixels) -> Self {
        Self { wide: [least, most], ..self }
    }

    pub fn on_open_change(self, told: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        Self { told: Some(Rc::new(told)), ..self }
    }
}

impl<T: 'static> RenderOnce for Opens<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { id, name, owner, rows, button, opener, focus, back, anchor, aside, wide, told } = self;
        let opener = opener.unwrap_or_else(|| {
            window.use_keyed_state(id.clone(), cx, |_, cx| Opener {
                button: focus.unwrap_or_else(|| cx.focus_handle()),
                back: None,
                open: None,
            })
        });
        opener.update(cx, |opener, _| opener.back = back);
        let (menu, focus) =
            (opener.read(cx).open.as_ref().map(|(menu, _)| menu.clone()), opener.read(cx).button.clone());
        let right = matches!(anchor, Anchor::TopRight | Anchor::BottomRight);
        Popover::new(id)
            .anchor(anchor)
            .offset(theme::TIGHT)
            .appearance(false)
            // The menu closes itself, and knows which others belong to it.
            .overlay_closable(false)
            .open(menu.is_some())
            .on_open_change(move |open, window, cx| {
                let menu = open.then(|| Menu::new(name, wide, &owner, rows.clone(), window, cx));
                Opener::show(&opener, menu, told.clone(), window, cx);
            })
            .trigger(button.track_focus(&focus))
            .content(move |_, _, _| {
                div().map(|d| if right { d.mr(-aside) } else { d.ml(-aside) }).children(menu.clone())
            })
    }
}

#[derive(Default)]
pub struct At(pub(super) Option<Placed>);

pub(super) struct Placed {
    pub(super) menu: Entity<Menu>,
    at: Point<Pixels>,
    back: Option<FocusHandle>,
    _closes: Subscription,
}

impl At {
    pub fn is_open(&self) -> bool {
        self.0.is_some()
    }

    pub fn show<T: 'static>(
        this: &Entity<Self>,
        at: Point<Pixels>,
        name: &'static str,
        owner: &Entity<T>,
        rows: impl Fn(&Entity<T>, &mut App) -> Vec<Row> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let back = this.read(cx).0.as_ref().map_or_else(|| window.focused(cx), |open| open.back.clone());
        let menu = Menu::new(name, [theme::SESSION_MENU, theme::MENU], owner, Rc::new(rows), window, cx);
        menu.update(cx, |menu, _| menu.whole = true);
        this.update(cx, |this, cx| {
            let closes = cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
                // A click that opened another menu gave it the keyboard already.
                let had = menu.read(cx).focus.contains_focused(window, cx);
                if let Some(back) = this.0.take().and_then(|open| open.back).filter(|_| had) {
                    back.focus(window, cx);
                }
                cx.notify();
            });
            this.0 = Some(Placed { menu, at, back, _closes: closes });
            cx.notify();
        });
    }
}

impl Render for At {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let layer = |child: Anchored| deferred(child).with_priority(layer_priority(POPUP_PRIORITY + 1));
        let menu = self.0.as_ref().map(|open| {
            // What is behind does not scroll away from it.
            let still = div()
                .w(window.viewport_size().width)
                .h(window.viewport_size().height)
                .on_scroll(|_, _, cx| cx.stop_propagation());
            [
                layer(anchored().position(Point::default()).child(still)),
                layer(anchored().position(open.at).snap_to_window_with_margin(theme::CLOSE).child(open.menu.clone())),
            ]
        });
        div().absolute().children(menu.into_iter().flatten())
    }
}
