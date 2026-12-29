use super::moving::Lifted;
use super::{Column, Entry, OpenWish};
use crate::theme;
use crate::ui::parts::{self, Tone, sign};
use crate::ui::popup::{At, Item, Row};
use crate::ui::{MoveEarlier, MoveLater, now, panel, secret};
use agentmind_desktop::app::Wish;
use agentmind_desktop::words;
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
        count: usize,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Entry { wish, pictures, words: said } = entry;
        let list = self.shared.wishes.read(cx);
        let starts = list.starts.as_ref() == Some(&wish.id);
        let can_move = count > 1 && !starts && !list.moves;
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
        let project = self.project.is_none().then(|| words::project(&wish.project).to_string());
        let ago = words::ago(wish.at, now());
        let writer = (!wish.writer.is_empty()).then(|| format!("From {}", wish.writer));
        let pictures = (*pictures > 0).then(|| words::count(*pictures, "picture"));
        let place = format!("{} of {count}", ix + 1);
        let label = [
            Some(said.to_string()),
            pictures.clone(),
            project.clone(),
            Some(ago.clone()),
            writer.clone(),
            starts.then(|| "Starting".into()),
            Some(place),
        ];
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
                    .child(div().flex_1().min_w_0().truncate().children(project))
                    .child(div().flex_none().font_features(theme::numbers()).child(ago)),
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
            .children(writer.map(|writer| {
                small()
                    .pt(px(7.))
                    .pb(theme::TIGHT)
                    .child(div().flex_1().min_w_0().child(secret::line("writer", &writer, cx)))
            }))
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
                let (id, wish) = (wish.id.clone(), wish.clone());
                d.on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = Some(id.clone());
                    cx.emit(OpenWish(wish.clone()));
                }))
                .on_mouse_down(MouseButton::Right, {
                    let id = entry.wish.id.clone();
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        // The column behind would take the keyboard back.
                        window.prevent_default();
                        cx.stop_propagation();
                        this.menu_of(id.clone(), event.position, window, cx);
                    })
                })
            });
        let card = if lifted { deferred(card).into_any_element() } else { card.into_any_element() };
        // Its space below goes along, so that the others make room for both.
        div().w_full().flex_none().pb(theme::NEAR).child(card).on_prepaint({
            let this = cx.entity().downgrade();
            move |bounds, _, cx| drop(this.update(cx, |this, _| this.places.get_mut(ix).map(|place| *place = bounds)))
        })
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
    let shared = this.read(cx).shared.clone();
    let projects = this.read(cx).projects(cx).into_iter().filter(|project| *project != wish.project);
    let beside = projects.map(|project| {
        let (shared, wish) = (shared.clone(), wish.clone());
        let name = words::project(&project).to_string();
        Row::Item(Item::new(name, IconName::Folder, move |window, cx| {
            shared.put_wish(wish.clone(), Some(project.clone()), window, cx)
        }))
    });
    let beside: Vec<_> = beside.collect();
    let (open, edited, lost) = (this.clone(), wish.clone(), wish);
    vec![
        Row::Item(Item {
            letter: Some("E"),
            ..Item::new("Edit", IconName::Pencil, move |_, cx| {
                open.update(cx, |_, cx| cx.emit(OpenWish(edited.clone())))
            })
        }),
        Row::Item(Item {
            name: "Move to".into(),
            icon: Some(Box::new(IconName::Folder.into())),
            off: beside.is_empty(),
            beside,
            find: Some("Find a project"),
            ..Item::default()
        }),
        Row::Rule,
        Row::Item(Item::new("Delete", IconName::Trash, move |window, cx| {
            shared.put_wish(lost.clone(), None, window, cx)
        })),
    ]
}
