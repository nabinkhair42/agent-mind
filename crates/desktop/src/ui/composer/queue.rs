//! The follow-ups on the tray behind the box: what each one waits for, and changing, removing and moving them.

use super::{Composer, Did, hint, refused, shelf, small_button};
use crate::theme;
use crate::ui::{MoveEarlier, MoveLater, SendNow, parts, secret};
use agentmind_desktop::app::Followup;
use agentmind_desktop::graph::State;
use agentmind_desktop::words::Notice;
use agentmind_desktop::{pictures, queue, words};
use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// A follow-up on its way to another place, by the pointer.
pub struct Lift {
    id: i64,
    /// Its row in the queue, and the row it would have now.
    from: usize,
    to: usize,
    /// Where in the row the pointer holds it, and how far it is from its row.
    grab: Pixels,
    by: Pixels,
    height: Pixels,
}

impl Lift {
    /// How far another row steps aside.
    fn room(&self, ix: usize) -> f32 {
        let height = f32::from(self.height);
        if ix > self.from && ix <= self.to {
            -height
        } else if ix < self.from && ix >= self.to {
            height
        } else {
            0.
        }
    }
}

/// What the pointer carries. The row itself moves on the tray, so nothing is drawn beside the pointer.
struct Lifted;

impl Render for Lifted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A follow-up on the tray while it is drawn once.
struct Row<'a> {
    followup: &'a Followup,
    /// It is in the box now, to be changed.
    edited: bool,
    /// All of its text shows.
    open: bool,
    can_move: bool,
    lifted: bool,
    /// What it waits for.
    waits: String,
    /// That, or that it failed.
    says: String,
    /// Why the person here cannot change it, and whether it can be removed all the same.
    fixed: Option<(String, bool)>,
}

impl Row<'_> {
    /// What the pointer is over, for the mark that becomes a handle.
    fn group(&self) -> SharedString {
        format!("followup-{}", self.followup.id).into()
    }
}

impl Composer {
    fn row(&self, ix: usize) -> Row<'_> {
        let followup = &self.queue[ix];
        let (id, edited) = (followup.id, self.edited() == Some(followup.id));
        let waits = match &self.session {
            _ if edited => "Not sent while you edit it".to_string(),
            Some(session) => words::waits(followup, session, &self.today),
            None => String::new(),
        };
        let says = match &followup.failed {
            Some(_) if followup.unsure => "May not have arrived".to_string(),
            Some(_) => "Not delivered".to_string(),
            None => waits.clone(),
        };
        Row {
            followup,
            edited,
            open: !followup.editable && self.unfolded.contains(&id),
            can_move: queue::movable(followup)
                && self.queue.iter().filter(|f| queue::movable(f)).count() > 1
                && !self.is_busy(),
            lifted: self.lift.as_ref().is_some_and(|lift| lift.id == id),
            waits,
            says,
            fixed: words::fixed(followup),
        }
    }

    /// The mark that says what happens to it. Under the pointer it becomes a handle, but the whole row can be dragged.
    fn mark(&self, row: &Row, cx: &App) -> Stateful<Div> {
        let Row { followup, can_move, lifted, .. } = *row;
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let state = self.session.as_ref().map_or(State::Ready, |s| s.state);
        let icon = match &followup.failed {
            Some(_) => Icon::new(IconName::CircleAlert).text_color(theme::danger(theme)).into_any_element(),
            // What may have reached an offline computer can stay like that for days.
            None if followup.sending && (state != State::Elsewhere || followup.to.is_none()) => {
                parts::spinner(theme::SMALL_ICON, quiet).into_any_element()
            }
            None => Icon::new(assets::IconName::ListEnd).text_color(quiet).into_any_element(),
        };
        let icon = div()
            .size_full()
            .when(can_move, |d| d.group_hover(row.group(), |d| d.invisible()))
            .when(lifted, |d| d.invisible())
            .child(icon);
        let handle = can_move.then(|| {
            let grip = Icon::new(assets::IconName::GripVertical).with_size(theme::SMALL_ICON).text_color(quiet);
            div()
                .absolute()
                .inset_0()
                .when(!lifted, |d| d.invisible().group_hover(row.group(), |d| d.visible()))
                .child(grip)
        });
        let about = SharedString::from(if can_move {
            format!("{}. Drag it to another place, or press", row.says)
        } else {
            row.says.clone()
        });
        let about = move |window: &mut Window, cx: &mut App| {
            let about = about.clone();
            let keys = move |cx: &App| {
                can_move.then(|| {
                    h_flex().gap(theme::TIGHT).children(
                        [&MoveEarlier as &dyn Action, &MoveLater]
                            .into_iter()
                            .filter_map(|to| Some(parts::caps(&parts::keys(to, cx)?, cx))),
                    )
                })
            };
            Tooltip::element(move |_, cx| {
                h_flex().gap(theme::CLOSE).child(div().min_w_0().child(about.clone())).children(keys(cx))
            })
            .max_w(theme::DIALOG_WIDTH)
            .build(window, cx)
        };
        div()
            .id("state")
            .relative()
            .flex_none()
            .size(theme::SMALL_ICON)
            .text_size(theme::SMALL_ICON)
            .child(icon)
            .children(handle)
            .tooltip(about)
    }

    /// Its text, and why it failed. A click opens it in the box, or unfolds it.
    fn words(&self, row: &Row, place: String, cx: &Context<Self>) -> Button {
        let Row { followup, open, .. } = *row;
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let (id, editable) = (followup.id, followup.editable);
        let sender =
            followup.from.as_ref().map(|name| div().flex_none().text_color(quiet).child(format!("From {name}")));
        let said = pictures::noted(&followup.text);
        let (picture, said) = (pictures::split(&said).0 > 0, pictures::words(&said));
        let text = if open {
            secret::whole("followup", said, cx)
        } else {
            secret::line("followup", &said.split_whitespace().collect::<Vec<_>>().join(" "), cx)
        };
        let icon = picture.then(|| {
            h_flex()
                .flex_none()
                .h(theme::CODE_LINE)
                .child(Icon::new(assets::IconName::Image).with_size(theme::SMALL_ICON).text_color(quiet))
        });
        let refusal = followup.failed.as_deref().map(words::refusal);
        let label = {
            let from = followup.from.as_ref().map_or(String::new(), |name| format!(" from {name}"));
            let with = if picture && said != "Picture" { "Picture, " } else { "" };
            let why = refusal.as_deref().or(row.fixed.as_ref().map(|(why, _)| why.as_str())).unwrap_or_default();
            format!("{}{from}, {place}: {with}{said} {why}", row.says)
        };
        let below = |color, words: String| {
            div().w_full().whitespace_normal().text_left().text_size(theme::SMALL).text_color(color).child(words)
        };
        Button::new("text")
            .text()
            .h_auto()
            .flex_1()
            .min_w_0()
            .py_0()
            .px(theme::TIGHT)
            // One that can be changed opens in the box. The others unfold.
            .when(!editable, |button| button.aria_expanded(open))
            .accessibility_label(label)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .text_size(theme::BODY)
                    .line_height(theme::CODE_LINE)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .gap(theme::CLOSE)
                            .children(sender)
                            .children(icon)
                            .child(div().flex_1().min_w_0().whitespace_normal().text_left().child(text)),
                    )
                    // A long reason would push the other rows out of the tray, so all of it comes with the text.
                    .children(
                        refusal.map(|why| {
                            below(theme::danger(theme), why).when(!open, |d| d.line_clamp(2).text_ellipsis())
                        }),
                    )
                    // The mark says it too.
                    .children((open && followup.failed.is_none()).then(|| below(quiet, format!("{}.", row.waits)))),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if editable {
                    return this.start_editing(id, window, cx);
                }
                match this.unfolded.iter().position(|open| *open == id) {
                    Some(ix) => drop(this.unfolded.remove(ix)),
                    None => this.unfolded.push(id),
                }
                cx.notify();
            }))
    }

    /// What the person can do with it, and before that what keeps it.
    fn actions(&self, row: &Row, held: Option<Notice>, cx: &mut Context<Self>) -> Div {
        // While it is edited the place of its buttons stays free, so its text does not move.
        let actions = h_flex().flex_none().justify_end().gap(theme::TIGHT).min_w(theme::WIDE * 2. + theme::TIGHT);
        if row.edited {
            return actions;
        }
        let followup = row.followup;
        let id = followup.id;
        let step = held
            .as_ref()
            .and_then(|held| held.step)
            .zip(self.session.as_ref())
            .and_then(|(step, session)| self.step_button(step, session, cx));
        let quiet = cx.theme().muted_foreground;
        // Without room for the words, the mark says them too.
        let held = held.map(|held| {
            let words = (!self.narrow).then(|| {
                div()
                    .id("held")
                    .role(Role::Status)
                    .flex_none()
                    .text_size(theme::SMALL)
                    .text_color(quiet)
                    .child(held.short)
                    .tooltip(hint(held.whole.into()))
            });
            h_flex().flex_none().gap(theme::CLOSE).children(words).children(step)
        });
        let act = |name: &'static str, icon: assets::IconName, words: &'static str| {
            Button::new(name)
                .ghost()
                .size(theme::WIDE)
                .p_0()
                .icon(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet))
                .accessibility_label(words)
                .tooltip(words)
        };
        let again = followup.failed.is_some().then(|| {
            parts::starts(small_button("again", "Send again", cx), assets::IconName::RefreshCw, self.runs(id))
                .disabled(self.is_busy() && !self.runs(id))
                .on_click(cx.listener(move |this, _, window, cx| this.send_again(id, window, cx)))
        });
        let dimmed = |id: &'static str, icon: assets::IconName| {
            let (why, _) = row.fixed.as_ref()?;
            let icon = Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet.opacity(0.4));
            Some(
                div()
                    .id(id)
                    .size(theme::WIDE)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon)
                    .tooltip(hint(why.into())),
            )
        };
        let removable = row.fixed.as_ref().map_or(!followup.sending, |(_, removable)| *removable);
        let (no_edit, no_remove) = (
            dimmed("no-edit", assets::IconName::Pencil),
            dimmed("no-remove", assets::IconName::Trash).filter(|_| !removable),
        );
        let edit = followup.editable.then(|| {
            act("edit", assets::IconName::Pencil, "Edit the follow-up")
                .on_click(cx.listener(move |this, _, window, cx| this.start_editing(id, window, cx)))
        });
        let remove = removable.then(|| {
            act("remove", assets::IconName::Trash, "Remove the follow-up")
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_remove(id, window, cx)))
        });
        actions
            .children(held)
            .children(again)
            .children(self.join(followup, cx))
            .children(no_edit)
            .children(edit)
            .children(no_remove)
            .children(remove)
    }

    /// Gives it to the agent while that works, when the agent can take it.
    fn join(&self, followup: &Followup, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.session.as_ref().is_some_and(|s| s.joinable) || !queue::joins(followup) {
            return None;
        }
        let id = followup.id;
        let first = self.queue.iter().find(|f| queue::joins(f)).is_some_and(|f| f.id == id);
        let button = parts::starts(small_button("send-now", "Send now", cx), IconName::ArrowUp, self.runs(id))
            .disabled(self.is_busy() && !self.runs(id));
        let button = button.on_click(cx.listener(move |this, _, window, cx| this.send_now(id, window, cx)));
        let words = "The agent reads it after this step";
        Some(if first {
            parts::keyed(button, words, &SendNow, cx).into_any_element()
        } else {
            button.tooltip(words).into_any_element()
        })
    }

    /// One line of the queue: a mark that says what happens to it, its text, and what the person can do.
    fn followup(
        &self,
        ix: usize,
        count: usize,
        held: Option<Notice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let row = self.row(ix);
        let (id, lift) = (row.followup.id, self.lift.as_ref());
        // The others make room for the lifted one. Nothing moves in its place, so the row under the pointer stays the same.
        let top = match lift {
            Some(lift) if row.lifted => lift.by,
            Some(lift) => px(transition(
                SharedString::from(format!("room-{id}")),
                lift.room(ix),
                Transition::new(theme::MOVE),
                window,
                cx,
            )),
            None => px(0.),
        };
        let icon = self.mark(&row, cx);
        let words = self.words(&row, format!("{} of {count}", ix + 1), cx);
        let actions = self.actions(&row, held, cx);
        let theme = cx.theme();
        // Everything stands on the first line, also when the row has more.
        let first = |d: Div| d.h(theme::QUEUE_ROW).flex().flex_none().items_center();
        let lifted_look =
            |d: Stateful<Div>| d.bg(theme::composer(theme)).when(!theme.is_dark(), |d| d.bg(theme.popover)).shadow_md();
        let slot = h_flex()
            .id(("followup", id as u64))
            .group(row.group())
            .role(Role::ListItem)
            .track_focus(&self.rows[&id])
            // The cursor stays in the text when somebody drags. The keyboard still comes here.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .key_context("Followup")
            .on_action(cx.listener(move |this, _: &MoveEarlier, window, cx| this.step(id, false, window, cx)))
            .on_action(cx.listener(move |this, _: &MoveLater, window, cx| this.step(id, true, window, cx)))
            .relative()
            .top(top)
            .flex_none()
            .w_full()
            .min_h(theme::QUEUE_ROW)
            .items_start()
            .gap(theme::CLOSE)
            .pl(theme::CLOSE)
            .pr(theme::TIGHT)
            .rounded(theme::NEAR)
            .when(lift.is_none(), |d| d.hover(|d| d.bg(theme.list_hover)))
            .when(row.edited, |d| d.bg(theme.list_active))
            .when(row.lifted, lifted_look)
            .child(first(div()).child(icon))
            // The text stands in line with the others, and the ring of the keyboard around it has some air.
            .child(div().flex_1().min_w_0().flex().mx(-theme::TIGHT).py(theme::ROW_SIDE).child(words))
            .child(first(div()).child(actions));
        let this = cx.entity();
        let slot = slot.when(row.can_move, |d| {
            d.on_drag(Lifted, move |_, at, _, cx| {
                this.update(cx, |this, cx| this.lift(id, at.y, cx));
                cx.new(|_| Lifted)
            })
        });
        // On top of the others while it is lifted.
        let slot = if row.lifted { deferred(slot).into_any_element() } else { slot.into_any_element() };
        div().w_full().flex_none().child(slot).on_prepaint({
            let this = cx.entity().downgrade();
            move |bounds, _, cx| drop(this.update(cx, |this, _| this.places.get_mut(ix).map(|place| *place = bounds)))
        })
    }

    fn lift(&mut self, id: i64, grab: Pixels, cx: &mut Context<Self>) {
        let Some(from) = self.queue.iter().position(|f| f.id == id) else { return };
        self.lift = Some(Lift { id, from, to: from, grab, by: px(0.), height: self.places[from].size.height });
        cx.notify();
    }

    /// The lifted row follows the pointer, and stays on the tray.
    fn drag(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(lift) = &mut self.lift else { return };
        let (Some(first), Some(last)) = (self.places.first(), self.places.last()) else { return };
        let Some(home) = self.places.get(lift.from) else { return };
        lift.by = (y - lift.grab).clamp(first.top(), (last.bottom() - lift.height).max(first.top())) - home.top();
        let middle = home.top() + lift.by + lift.height / 2.;
        // It passes a row when its middle does.
        lift.to =
            self.places.iter().enumerate().filter(|(ix, place)| *ix != lift.from && place.center().y < middle).count();
        // The next row in that direction comes into view, so the way goes on in a long queue.
        let ahead = if lift.to < lift.from { lift.to.saturating_sub(1) } else { lift.to + 1 };
        self.scroll.scroll_to_item(ahead.min(self.places.len() - 1));
        cx.notify();
    }

    fn drop_lifted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lift) = self.lift.take() else { return };
        cx.notify();
        if self.queue.get(lift.from).is_some_and(|f| f.id == lift.id) {
            self.place(lift.from, lift.to, window, cx);
        }
    }

    fn step(&mut self, id: i64, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.queue.iter().position(|f| f.id == id).filter(|_| !self.is_busy());
        if let Some((from, to)) = from.and_then(|from| Some((from, queue::step(&self.queue, from, down)?))) {
            self.place(from, to, window, cx);
            self.said = format!("Now {} of {}", to + 1, self.queue.len()).into();
        }
    }

    fn place(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some(before)) =
            (self.session.as_ref().map(|s| s.id.clone()), queue::before(&self.queue, from, to))
        else {
            return;
        };
        let backend = self.shared.backend.clone();
        let row = self.queue.remove(from);
        let id = row.id;
        self.queue.insert(to, row.clone());
        self.all.retain(|f| f.id != id);
        let place = before.and_then(|before| self.all.iter().position(|f| f.id == before)).unwrap_or(self.all.len());
        self.all.insert(place, row);
        self.hand_over(
            "The follow-up was not moved.",
            window,
            cx,
            move || backend.move_followup(&session, id, before),
            |_, _, _| {},
            |_| {},
        );
        cx.emit(Did::Read);
    }

    pub(super) fn tray(
        &mut self,
        question: Option<AnyElement>,
        held: Option<Notice>,
        trouble: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let count = self.queue.len();
        self.places.resize(count, Bounds::default());
        self.rows.retain(|id, _| self.queue.iter().any(|f| f.id == *id));
        for followup in &self.queue {
            self.rows.entry(followup.id).or_insert_with(|| cx.focus_handle());
        }
        // It ended without a drop, or its row is gone: then everything goes back.
        if self.lift.as_ref().is_some_and(|lift| {
            !cx.has_active_drag() || self.queue.get(lift.from).is_none_or(|f| f.id != lift.id || !queue::movable(f))
        }) {
            self.lift = None;
        }
        // The row that the keyboard comes to may be out of sight.
        let reached = self.queue.iter().position(|f| self.rows[&f.id].contains_focused(window, cx));
        let id = reached.map(|ix| self.queue[ix].id);
        if let Some(ix) = reached.filter(|_| id != self.reached && window.last_input_was_keyboard()) {
            self.scroll.scroll_to_item(ix);
        }
        self.reached = id;
        let waits = self.queue.iter().position(|f| f.failed.is_none() && !f.sending);
        let rows: Vec<_> = (0..count)
            .map(|ix| {
                self.followup(ix, count, held.clone().filter(|_| waits == Some(ix)), window, cx).into_any_element()
            })
            .collect();
        let list = v_flex()
            .id("queue")
            .role(Role::List)
            .aria_label("Follow-ups")
            .max_h(theme::QUEUE.min(window.viewport_size().height * theme::QUEUE_SHARE))
            .overflow_y_scroll()
            // Inside, so that a row that is cut off goes on behind the edges.
            .p(theme::TIGHT)
            .track_scroll(&self.scroll)
            .children(rows)
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Lifted>, _, cx| this.drag(event.event.position.y, cx)),
            )
            // Wherever the pointer lets go.
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)));
        let folder = self
            .session
            .as_ref()
            .filter(|session| session.computer.is_none())
            .and_then(|session| session.folder.clone());
        let said = LiveRegion::new("moved", self.said.clone()).absolute().size_0().overflow_hidden();
        (count > 0 || trouble.is_some() || question.is_some()).then(|| {
            shelf(cx)
                .children(question)
                .children((count > 0).then_some(list))
                .children(trouble.map(|why| refused(why, folder, cx)))
                .child(said)
        })
    }
}
