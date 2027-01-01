use super::column::Writes;
use super::moving::Lifted;
use super::{Column, Entry, OpenWish};
use crate::theme;
use crate::ui::parts::{self, Tone, sign};
use crate::ui::popup::{At, Item, Row};
use crate::ui::{MoveEarlier, MoveLater, now, panel, secret};
use agentmind_desktop::app::{App as Backend, Wish};
use agentmind_desktop::{wishes, words};
use gpui_kit::assets::IconName;
use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, ElementExt as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const LINES: usize = 4;

impl Column {
    pub(super) fn card(
        &self,
        ix: usize,
        entry: &Entry,
        next: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Entry { wish, pictures, words: said } = entry;
        let list = self.shared.wishes.read(cx);
        // Also on the way to its session on another device.
        let starts = list.starts.as_ref() == Some(&wish.id) || wish.now;
        let (own, count) = (ix < self.own, self.own);
        let can_move = own && count > 1 && !starts && !list.moves;
        let lifted = self.lift.as_ref().is_some_and(|lift| lift.id == wish.id);
        let selected = self.selected.as_ref() == Some(&wish.id) && self.focus.is_focused(window);
        // Nothing moves in its place, so the card under the pointer stays the same.
        let top = match &self.lift {
            Some(lift) if lifted => lift.by,
            Some(lift) => px(transition(
                SharedString::from(format!("room-{}", wish.id)),
                lift.room(ix),
                Transition::new(theme::MOVE),
                window,
                cx,
            )),
            None => px(0.),
        };
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let edited = matches!(&self.writes, Some(Writes::Old(now, _)) if now.id == wish.id);
        // Its space below goes along, so that the others make room for both.
        let placed = |card: AnyElement, cx: &Context<Self>| {
            let this = cx.entity().downgrade();
            let see = move |bounds, _: &mut Window, cx: &mut App| {
                drop(this.update(cx, |this, _| this.places.get_mut(ix).map(|place| *place = bounds)))
            };
            div().w_full().flex_none().pb(theme::NEAR).child(card).on_prepaint(see).into_any_element()
        };
        if edited {
            return placed(self.field(window, cx).into_any_element(), cx);
        }
        let state = match () {
            _ if starts => "Starting",
            _ if next => "Next",
            _ => "",
        };
        let waits = own && !wish.may_run();
        let ago = words::ago(wish.at, now());
        let writer = (!wish.writer.is_empty()).then(|| format!("From {}", wish.writer));
        let pictures = (*pictures > 0).then(|| words::count(*pictures, "picture"));
        let place = own.then(|| format!("{} of {count}", ix + 1));
        let label =
            [Some(said.to_string()), pictures.clone(), Some(state.into()), Some(ago.clone()), writer.clone(), place];
        let label = label.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
        let small = || {
            h_flex().px(theme::NEAR).gap(theme::CLOSE).text_size(theme::SMALL).line_height(px(16.)).text_color(quiet)
        };
        let said = (!said.is_empty()).then(|| secret::lines("wish", said, LINES, cx));
        let pictures = pictures.map(|pictures| {
            h_flex()
                .gap(theme::CLOSE)
                .text_color(quiet)
                .child(Icon::new(IconName::Image).with_size(theme::SMALL_ICON).flex_none())
                .child(pictures)
        });
        let id = wish.id.clone();
        let goes = (own && !waits && !starts && wishes::can_start(&self.session)).then(|| {
            parts::icon(SharedString::from(format!("start-{id}")), IconName::ArrowUp, "Start now")
                .size(theme::BADGE)
                .rounded(theme::SMALL_RADIUS)
                // Without it the header is as high as with it.
                .my(px(-2.))
                .mr(-theme::TIGHT)
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start(id.clone(), window, cx)
                    }
                }))
        });
        let act = ((waits || !own) && words::sending(&self.session).is_ok()).then(|| {
            let (name, about) = if own { ("allow", "Allow") } else { ("take", "Add to this session") };
            let (wish, at) = (wish.clone(), self.session.id.clone());
            parts::small(parts::normal(SharedString::from(format!("{name}-{id}")), about)).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    let (wish, at) = (wish.clone(), at.clone());
                    let ask = move |backend: &Backend| match own {
                        true => backend.allow_wish(&wish.id),
                        false => backend.keep_wish(&wish.id, &at, "", &wish.text),
                    };
                    this.ask(ask, window, cx);
                },
            ))
        });
        let theme = cx.theme();
        let card = panel::tray(cx)
            .id(ElementId::Name(wish.id.clone().into()))
            .role(Role::Button)
            .aria_label(label)
            .group("card")
            .relative()
            .top(top)
            .w_full()
            .when(lifted, |d| d.shadow_md())
            .when(self.lift.is_none() && !starts, |d| {
                d.cursor_pointer().hover(|d| d.bg(theme.muted.blend(theme.list_hover)))
            })
            .child(
                small()
                    .pt(px(5.))
                    .pb(px(7.))
                    .child(self.mark(starts, can_move, lifted, cx))
                    .child(div().flex_1().min_w_0().truncate().child(state))
                    .child(div().flex_none().font_features(theme::numbers()).child(ago))
                    .children(goes),
            )
            .child(
                panel::surface(cx)
                    .p(theme::NEAR)
                    .gap(theme::TIGHT)
                    .text_size(theme::BODY)
                    .line_height(px(20.))
                    .children(said)
                    .children(pictures),
            )
            .when(writer.is_some() || act.is_some(), |d| {
                d.child(
                    small()
                        .min_h(theme::QUEUE_ROW)
                        .pt(theme::TIGHT)
                        .when(act.is_some(), |d| d.pr(px(0.)))
                        .child(
                            div().flex_1().min_w_0().children(writer.map(|writer| secret::line("writer", &writer, cx))),
                        )
                        .children(act),
                )
            })
            .when(selected, |d| {
                d.child(div().absolute().inset_0().rounded(theme::TRAY_RADIUS).border_2().border_color(theme.ring))
            });
        let (this, id) = (cx.entity(), wish.id.clone());
        let card = card
            .when(can_move, |d| {
                d.on_drag(Lifted, move |_, at, _, cx| {
                    this.update(cx, |this, cx| this.lift(id.clone(), at.y, cx));
                    cx.new(|_| Lifted)
                })
            })
            .when(!starts, |d| {
                let id = wish.id.clone();
                d.on_click(cx.listener(move |this, _, window, cx| this.edit(&id, window, cx))).on_mouse_down(
                    MouseButton::Right,
                    {
                        let id = entry.wish.id.clone();
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            // The column behind would take the keyboard back.
                            window.prevent_default();
                            cx.stop_propagation();
                            this.menu_of(id.clone(), event.position, window, cx);
                        })
                    },
                )
            });
        let card = if lifted { deferred(card).into_any_element() } else { card.into_any_element() };
        placed(card, cx)
    }

    fn start(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.id.clone();
        self.ask(move |backend| backend.start_wish(&session, &id), window, cx);
    }

    fn mark(&self, starts: bool, can_move: bool, lifted: bool, cx: &App) -> AnyElement {
        if starts {
            return sign(Tone::Busy, cx);
        }
        let icon = |icon| Icon::new(icon).with_size(theme::SMALL_ICON).text_color(cx.theme().muted_foreground);
        let about = move |window: &mut Window, cx: &mut App| {
            Tooltip::element(move |_, cx| {
                let keys = [&MoveEarlier as &dyn Action, &MoveLater].into_iter().filter_map(|to| parts::keys(to, cx));
                let keys: Vec<_> = keys.map(|keys| parts::caps(&keys, cx)).collect();
                h_flex().gap(theme::CLOSE).child("Drag it to another place, or press").children(keys)
            })
            .build(window, cx)
        };
        div()
            .id("mark")
            .relative()
            .flex_none()
            .size(theme::SMALL_ICON)
            .child(
                div()
                    .when(can_move, |d| d.group_hover("card", |d| d.invisible()))
                    .when(lifted, |d| d.invisible())
                    .child(icon(IconName::Lightbulb)),
            )
            .when(can_move || lifted, |d| {
                let grip = div().absolute().inset_0().child(icon(IconName::GripVertical));
                d.child(grip.when(!lifted, |d| d.invisible().group_hover("card", |d| d.visible()))).tooltip(about)
            })
            .into_any_element()
    }

    pub(super) fn menu_of(&mut self, id: String, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.shared.wishes.read(cx).starts.as_ref() == Some(&id) {
            return;
        }
        self.selected = Some(id.clone());
        cx.notify();
        let (menu, this) = (self.menu.clone(), cx.entity());
        // The menu reads this column while it opens.
        window.defer(cx, move |window, cx| {
            let rows = move |this: &Entity<Self>, cx: &mut App| {
                let wish = this.read(cx).shared.wishes.read(cx).get(&id).cloned();
                wish.map(|wish| rows(this, wish, cx)).unwrap_or_default()
            };
            At::show(&menu, at, "Wish", &this, rows, window, cx);
        });
    }
}

fn rows(this: &Entity<Column>, wish: Wish, cx: &mut App) -> Vec<Row> {
    let column = this.read(cx);
    let (shared, session) = (column.shared.clone(), column.session.clone());
    let (goes, id) = (wish.may_run() && wishes::can_start(&session), wish.id.clone());
    let (open, begin, task) = (this.clone(), this.clone(), this.clone());
    let (edited, started) = (id.clone(), id.clone());
    let project = session.own_project().to_string();
    let mut rows = vec![Row::Item(Item {
        letter: Some("E"),
        ..Item::new("Edit", IconName::Pencil, move |window, cx| {
            open.update(cx, |this, cx| this.edit(&edited, window, cx))
        })
    })];
    rows.extend(goes.then(|| {
        Row::Item(Item::new("Start now", IconName::ArrowUp, move |window, cx| {
            begin.update(cx, |this, cx| this.start(started.clone(), window, cx))
        }))
    }));
    rows.extend([
        Row::Item(Item::new("Start as a new task", IconName::Plus, move |_, cx| {
            task.update(cx, |_, cx| cx.emit(OpenWish { id: id.clone(), project: project.clone() }))
        })),
        Row::Rule,
        Row::Item(Item {
            loses: true,
            ..Item::new("Delete", IconName::Trash, move |window, cx| shared.delete_wish(wish.clone(), window, cx))
        }),
    ]);
    rows
}
