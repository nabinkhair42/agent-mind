//! The follow-ups on the tray behind the box: what each one waits for, and changing, removing and moving them.

use super::{Composer, Did, hint, refused, shelf, small_button};
use crate::theme;
use crate::ui::{MoveEarlier, MoveLater, SendNow, parts, secret};
use agentmind_desktop::graph::State;
use agentmind_desktop::words::Notice;
use agentmind_desktop::{pictures, queue, words};
use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex};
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

impl Composer {
    /// One line of the queue: a mark that says what happens to it, its text, and what the person can do.
    fn followup(&self, ix: usize, count: usize, held: Option<Notice>, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (followup, place) = (&self.queue[ix], format!("{} of {count}", ix + 1));
        let (row, lift) = (&self.rows[&followup.id], self.lift.as_ref());
        let lifted = lift.is_some_and(|lift| lift.id == followup.id);
        // The others make room for the lifted one. Nothing moves in its place, so the row under the pointer stays the same.
        let top = match lift {
            Some(lift) if lifted => lift.by,
            Some(lift) => px(transition(SharedString::from(format!("room-{}", followup.id)), lift.room(ix), Transition::new(theme::MOVE), window, cx)),
            None => px(0.),
        };
        let can_move = queue::movable(followup) && self.queue.iter().filter(|f| queue::movable(f)).count() > 1 && !self.is_busy();
        let step = held.as_ref().and_then(|held| held.step).zip(self.session.as_ref()).and_then(|(step, session)| self.step_button(step, session, cx));
        let theme = cx.theme();
        let id = followup.id;
        let quiet = cx.theme().muted_foreground;
        let (editable, edited) = (followup.editable, self.edited() == Some(id));
        let open = !editable && self.unfolded.contains(&id);
        let state = self.session.as_ref().map_or(State::Ready, |s| s.state);
        let waits = match &self.session {
            _ if edited => "Not sent while you edit it".to_string(),
            Some(session) => words::waits(followup, session, &self.today),
            None => String::new(),
        };
        let (says, icon) = match &followup.failed {
            Some(_) => (if followup.unsure { "May not have arrived" } else { "Not delivered" }.to_string(), Icon::new(IconName::CircleAlert).text_color(theme::danger(theme)).into_any_element()),
            // What may have reached an offline computer can stay like that for days.
            None if followup.sending && (state != State::Elsewhere || followup.to.is_none()) => (waits.clone(), parts::spinner(theme::SMALL_ICON, quiet).into_any_element()),
            None => (waits.clone(), Icon::new(assets::IconName::ListEnd).text_color(quiet).into_any_element()),
        };
        let group = SharedString::from(format!("followup-{id}"));
        // Under the pointer the mark becomes a handle, but the whole row can be dragged.
        let icon = div().size_full().when(can_move, |d| d.group_hover(group.clone(), |d| d.invisible())).when(lifted, |d| d.invisible()).child(icon);
        let handle = can_move.then(|| {
            let grip = Icon::new(assets::IconName::GripVertical).with_size(theme::SMALL_ICON).text_color(quiet);
            div().absolute().inset_0().when(!lifted, |d| d.invisible().group_hover(group.clone(), |d| d.visible())).child(grip)
        });
        let about = SharedString::from(if can_move { format!("{says}. Drag it to another place, or press") } else { says.clone() });
        let about = move |window: &mut Window, cx: &mut App| {
            let about = about.clone();
            let keys = move |cx: &App| can_move.then(|| h_flex().gap(theme::TIGHT).children([&MoveEarlier as &dyn Action, &MoveLater].into_iter().filter_map(|to| Some(parts::caps(&parts::keys(to, cx)?, cx)))));
            Tooltip::element(move |_, cx| h_flex().gap(theme::CLOSE).child(div().min_w_0().child(about.clone())).children(keys(cx))).max_w(theme::DIALOG_WIDTH).build(window, cx)
        };
        let icon = div().id("state").relative().flex_none().size(theme::SMALL_ICON).text_size(theme::SMALL_ICON).child(icon).children(handle).tooltip(about);
        let sender = followup.from.as_ref().map(|name| div().flex_none().text_color(quiet).child(format!("From {name}")));
        let said = pictures::noted(&followup.text);
        let (picture, said) = (pictures::split(&said).0 > 0, pictures::words(&said));
        let text = if open { secret::whole("followup", said, cx) } else { secret::line("followup", &said.split_whitespace().collect::<Vec<_>>().join(" "), cx) };
        let picture = picture.then(|| h_flex().flex_none().h(theme::CODE_LINE).child(Icon::new(assets::IconName::Image).with_size(theme::SMALL_ICON).text_color(quiet)));
        let from = followup.from.as_ref().map_or(String::new(), |name| format!(" from {name}"));
        let fixed = words::fixed(followup);
        let refusal = followup.failed.as_deref().map(words::refusal);
        let below = |color, words: String| div().w_full().whitespace_normal().text_left().text_size(theme::SMALL).text_color(color).child(words);
        let words = Button::new("text")
            .text()
            .h_auto()
            .flex_1()
            .min_w_0()
            .py_0()
            .px(theme::TIGHT)
            // One that can be changed opens in the box. The others unfold.
            .when(!editable, |button| button.aria_expanded(open))
            .accessibility_label(format!("{says}{from}, {place}: {}{said} {}", if picture.is_some() && said != "Picture" { "Picture, " } else { "" }, refusal.as_deref().or(fixed.as_ref().map(|(why, _)| why.as_str())).unwrap_or_default()))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .text_size(theme::BODY)
                    .line_height(theme::CODE_LINE)
                    .child(h_flex().w_full().min_w_0().items_start().gap(theme::CLOSE).children(sender).children(picture).child(div().flex_1().min_w_0().whitespace_normal().text_left().child(text)))
                    // A long reason would push the other rows out of the tray, so all of it comes with the text.
                    .children(refusal.map(|why| below(theme::danger(theme), why).when(!open, |d| d.line_clamp(2).text_ellipsis())))
                    // The mark says it too.
                    .children((open && followup.failed.is_none()).then(|| below(quiet, format!("{waits}.")))),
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
            }));
        let act = |name: &'static str, icon: assets::IconName, words: &'static str| {
            Button::new(name).ghost().size(theme::WIDE).p_0().icon(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet)).accessibility_label(words).tooltip(words)
        };
        let again = followup.failed.is_some().then(|| {
            parts::starts(small_button("again", "Send again", cx), assets::IconName::RefreshCw, self.runs(id)).disabled(self.is_busy() && !self.runs(id)).on_click(cx.listener(move |this, _, window, cx| this.send_again(id, window, cx)))
        });
        let joins = self.session.as_ref().is_some_and(|s| s.joinable) && queue::joins(followup);
        let first = self.queue.iter().find(|f| queue::joins(f)).is_some_and(|f| f.id == id);
        let join = joins.then(|| {
            let button = parts::starts(small_button("send-now", "Send now", cx), IconName::ArrowUp, self.runs(id)).disabled(self.is_busy() && !self.runs(id));
            let button = button.on_click(cx.listener(move |this, _, window, cx| this.send_now(id, window, cx)));
            let words = "The agent reads it after this step";
            if first { parts::keyed(button, words, &SendNow, cx).into_any_element() } else { button.tooltip(words).into_any_element() }
        });
        // What keeps it, and the one thing that can be done about that. Without room for the words, the mark says them too.
        let held = held.map(|held| {
            let words = (!self.narrow).then(|| {
                div().id("held").role(Role::Status).flex_none().text_size(theme::SMALL).text_color(quiet).child(held.short).tooltip(hint(held.whole.into()))
            });
            h_flex().flex_none().gap(theme::CLOSE).children(words).children(step)
        });
        let dimmed = |id: &'static str, icon: assets::IconName| {
            let (why, _) = fixed.as_ref()?;
            let icon = Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet.opacity(0.4));
            Some(div().id(id).size(theme::WIDE).flex().items_center().justify_center().child(icon).tooltip(hint(why.into())))
        };
        let removable = fixed.as_ref().map_or(!followup.sending, |(_, removable)| *removable);
        let (no_edit, no_remove) = (dimmed("no-edit", assets::IconName::Pencil), dimmed("no-remove", assets::IconName::Trash).filter(|_| !removable));
        let edit = editable.then(|| {
            act("edit", assets::IconName::Pencil, "Edit the follow-up").on_click(cx.listener(move |this, _, window, cx| this.start_editing(id, window, cx)))
        });
        let remove = removable.then(|| {
            act("remove", assets::IconName::Trash, "Remove the follow-up").on_click(cx.listener(move |this, _, window, cx| this.ask_to_remove(id, window, cx)))
        });
        // While it is edited the place of its buttons stays free, so its text does not move.
        let actions = h_flex().flex_none().justify_end().gap(theme::TIGHT).min_w(theme::WIDE * 2. + theme::TIGHT);
        let actions = actions.when(!edited, |d| d.children(held).children(again).children(join).children(no_edit).children(edit).children(no_remove).children(remove));
        // Everything stands on the first line, also when the row has more.
        let first = |d: Div| d.h(theme::QUEUE_ROW).flex().flex_none().items_center();
        let lifted_look = |d: Stateful<Div>| d.bg(theme::composer(theme)).when(!theme.is_dark(), |d| d.bg(theme.popover)).shadow_md();
        let slot = h_flex()
            .id(("followup", id as u64))
            .group(group)
            .role(Role::ListItem)
            .track_focus(row)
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
            .when(edited, |d| d.bg(theme.list_active))
            .when(lifted, lifted_look)
            .child(first(div()).child(icon))
            // The text stands in line with the others, and the ring of the keyboard around it has some air.
            .child(div().flex_1().min_w_0().flex().mx(-theme::TIGHT).py(theme::ROW_SIDE).child(words))
            .child(first(div()).child(actions));
        let this = cx.entity();
        let slot = slot.when(can_move, |d| {
            d.on_drag(Lifted, move |_, at, _, cx| {
                this.update(cx, |this, cx| this.lift(id, at.y, cx));
                cx.new(|_| Lifted)
            })
        });
        // On top of the others while it is lifted.
        let slot = if lifted { deferred(slot).into_any_element() } else { slot.into_any_element() };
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
        lift.to = self.places.iter().enumerate().filter(|(ix, place)| *ix != lift.from && place.center().y < middle).count();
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
        let (Some(session), Some(before)) = (self.session.as_ref().map(|s| s.id.clone()), queue::before(&self.queue, from, to)) else { return };
        let backend = self.shared.backend.clone();
        let row = self.queue.remove(from);
        let id = row.id;
        self.queue.insert(to, row.clone());
        self.all.retain(|f| f.id != id);
        let place = before.and_then(|before| self.all.iter().position(|f| f.id == before)).unwrap_or(self.all.len());
        self.all.insert(place, row);
        self.hand_over("The follow-up was not moved.", window, cx, move || backend.move_followup(&session, id, before), |_, _, _| {}, |_| {});
        cx.emit(Did::Read);
    }

    pub(super) fn tray(&mut self, question: Option<AnyElement>, held: Option<Notice>, trouble: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let count = self.queue.len();
        self.places.resize(count, Bounds::default());
        self.rows.retain(|id, _| self.queue.iter().any(|f| f.id == *id));
        for followup in &self.queue {
            self.rows.entry(followup.id).or_insert_with(|| cx.focus_handle());
        }
        // It ended without a drop, or its row is gone: then everything goes back.
        if self.lift.as_ref().is_some_and(|lift| !cx.has_active_drag() || self.queue.get(lift.from).is_none_or(|f| f.id != lift.id || !queue::movable(f))) {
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
        let rows: Vec<_> = (0..count).map(|ix| self.followup(ix, count, held.clone().filter(|_| waits == Some(ix)), window, cx).into_any_element()).collect();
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
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<Lifted>, _, cx| this.drag(event.event.position.y, cx)))
            // Wherever the pointer lets go.
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)));
        let folder = self.session.as_ref().filter(|session| session.computer.is_none()).and_then(|session| session.folder.clone());
        let said = LiveRegion::new("moved", self.said.clone()).absolute().size_0().overflow_hidden();
        (count > 0 || trouble.is_some() || question.is_some()).then(|| shelf(cx).children(question).children((count > 0).then_some(list)).children(trouble.map(|why| refused(why, folder, cx))).child(said))
    }
}
