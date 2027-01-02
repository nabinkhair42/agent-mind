mod moving;

pub use moving::Lift;
use moving::Lifted;

use super::{Composer, Did, hint, outside, shelf, small_button};
use crate::theme;
use crate::ui::{MoveEarlier, MoveLater, SendNow, parts, secret};
use agentmind_desktop::app::{Blocked, Followup, is_elsewhere, no_answer};
use agentmind_desktop::graph::{Agent, Session, State};
use agentmind_desktop::keeper::{self, Turn};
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
use std::sync::Arc;

struct Row<'a> {
    followup: &'a Followup,
    edited: bool,
    open: bool,
    can_move: bool,
    lifted: bool,
    /// It changes something, so the running turn does not take it.
    starts: Option<Notice>,
    /// The running turn takes it, and whether it is the first one, which Send now's key sends.
    joins: Option<bool>,
    /// Enter sends it from an empty box.
    enters: bool,
    waits: String,
    says: String,
    /// Why the person here cannot change it, and whether it can be removed all the same.
    fixed: Option<(String, bool)>,
}

/// What every row needs from the whole queue, worked out once for each frame and not for each row.
struct Whole {
    count: usize,
    movable: usize,
    first: Option<usize>,
    enters: Option<usize>,
}

impl Row<'_> {
    fn group(&self) -> SharedString {
        format!("followup-{}", self.followup.id).into()
    }
}

impl Composer {
    /// Why a message did not go, as the tray says it. The line of one that another agent sent says the same (issue 118).
    pub(super) fn refusal(&self, why: &str) -> String {
        self.session.as_ref().map_or_else(|| words::refusal(why), |session| refusal(why, session))
    }

    fn row(&self, ix: usize, whole: &Whole, goes: Option<Result<(), Notice>>) -> Row<'_> {
        let followup = &self.queue[ix];
        let (id, edited) = (followup.id, self.edited() == Some(followup.id));
        let joins = matches!(goes, Some(Ok(()))).then_some(whole.first == Some(ix));
        let starts = goes.and_then(Result::err);
        let waits = match self.seen() {
            _ if edited => "Not sent while you edit it".to_string(),
            _ if let Some(starts) = &starts => starts.whole.clone(),
            Some(session) => words::waits(followup, &session, &self.today),
            None => String::new(),
        };
        let says = match &followup.failed {
            Some(why) if no_answer(why) => "No answer".to_string(),
            Some(_) if followup.unsure => "May not have arrived".to_string(),
            Some(_) => "Not delivered".to_string(),
            None => waits.clone(),
        };
        Row {
            followup,
            edited,
            open: !followup.editable && self.unfolded.contains(&id),
            can_move: queue::movable(followup) && whole.movable > 1 && !self.is_busy(),
            lifted: self.lift.as_ref().is_some_and(|lift| lift.id == id),
            starts,
            joins,
            enters: whole.enters == Some(ix),
            waits,
            says,
            fixed: words::fixed(followup),
        }
    }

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

    fn words(&self, row: &Row, place: String, cx: &Context<Self>) -> Button {
        let Row { followup, open, .. } = *row;
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let (id, editable) = (followup.id, followup.editable);
        let sender =
            followup.from.as_ref().map(|name| div().flex_none().text_color(quiet).child(format!("From {name}")));
        let said = pictures::noted(&followup.text);
        let said = pictures::brief(&said);
        let (picture, said) = (pictures::split(&said).0 > 0, pictures::words(&said));
        // The row of a teammate can have the sign alone.
        let sign = picture && pictures::taken(&followup.text).1.is_empty();
        let text = if open {
            secret::whole("followup", said, cx)
        } else {
            secret::line("followup", &said.split_whitespace().collect::<Vec<_>>().join(" "), cx)
        };
        let icon = sign.then(|| {
            h_flex()
                .flex_none()
                .h(theme::CODE_LINE)
                .child(Icon::new(assets::IconName::Image).with_size(theme::SMALL_ICON).text_color(quiet))
        });
        let refusal = followup.failed.as_deref().map(|why| self.refusal(why));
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
            let words = (!self.narrow && !held.short.is_empty()).then(|| {
                let more = held.whole != held.short;
                div()
                    .id("held")
                    .role(Role::Status)
                    .flex_none()
                    .text_size(theme::SMALL)
                    .text_color(quiet)
                    .child(held.short)
                    .when(more, |d| outside(d, held.whole.into()))
                    .test_support()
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
        // Again it goes only after the person has switched back.
        let named = followup.failed.as_deref().and_then(Blocked::named);
        let own = self.session.as_ref().and_then(|session| session.account.as_ref()).map(|own| own.id.clone());
        let quote = own.filter(|_| named == Some(Blocked::OtherThoughts)).map(|own| {
            small_button("quote", "New session with a quote", cx)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Did::OtherAccount(own.clone()))))
        });
        // Again it would fail for the same reason.
        let elsewhere = followup.failed.as_deref().is_some_and(is_elsewhere);
        let come = (elsewhere && self.can_come()).then(|| self.come_button("come-with-it", Some(id), cx));
        let goes = |session: &Arc<Session>| !session.comes() && words::goes_there(session);
        let there = (elsewhere && self.session.as_ref().is_some_and(goes)).then(|| {
            small_button("send-there", "Send it there", cx)
                .disabled(self.is_busy())
                .on_click(cx.listener(move |this, _, window, cx| this.send_there(id, window, cx)))
        });
        // Only for a folder of this device: another one takes no yes from here.
        let folder = self.session.as_ref().filter(|session| session.computer.is_none()).and_then(|s| s.folder.clone());
        let trust = folder.filter(|_| named == Some(Blocked::FolderNotTrusted)).map(|folder| {
            small_button("trust", "Trust folder", cx)
                .disabled(self.is_busy())
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_trust(id, folder.clone(), window, cx)))
        });
        let again = (followup.failed.is_some() && come.is_none() && there.is_none() && trust.is_none()).then(|| {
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
        let edit = (followup.editable && !self.session.as_deref().is_some_and(Self::folder_gone)).then(|| {
            act("edit", assets::IconName::Pencil, "Edit the follow-up")
                .on_click(cx.listener(move |this, _, window, cx| this.start_editing(id, window, cx)))
        });
        let remove = removable.then(|| {
            let icon = Icon::new(assets::IconName::Trash).with_size(theme::SMALL_ICON);
            parts::takes_away(act("remove", assets::IconName::Trash, "Remove the follow-up").icon(icon), cx)
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_remove(id, window, cx)))
        });
        actions
            .children(held)
            .children(there)
            .children(come)
            .children(quote)
            .children(trust)
            .children(again)
            .children(self.join(row, cx))
            .children(no_edit)
            .children(edit)
            .children(no_remove)
            .children(remove)
    }

    fn join(&self, row: &Row, cx: &Context<Self>) -> Option<AnyElement> {
        let id = row.followup.id;
        let Some(first) = row.joins else { return self.stop_and_send_button(row, cx) };
        let button = parts::starts(small_button("send-now", "Send now", cx), IconName::ArrowUp, self.runs(id))
            .disabled(self.is_busy() && !self.runs(id));
        let button = button.on_click(cx.listener(move |this, _, window, cx| this.send_now(id, window, cx)));
        let words = if row.enters { "Send now (Enter)" } else { words::READS_IT };
        Some(if first {
            parts::keyed(button, words, &SendNow, cx).into_any_element()
        } else {
            button.tooltip(words).into_any_element()
        })
    }

    /// In the place of "Send now" where the running turn cannot take it (issue 133). No key does it: from an empty box the
    /// key of Send now never stops a turn.
    fn stop_and_send_button(&self, row: &Row, cx: &Context<Self>) -> Option<AnyElement> {
        let (followup, session) = (row.followup, self.session.as_ref()?);
        let own = followup.from.is_none() && followup.by.is_none() && followup.failed.is_none() && !followup.sending;
        let stops = self.turn.is_some() && !self.ended && keeper::can(session, Turn::Named).stop.yes();
        if !own || !stops || !takes_after_stop(session) {
            return None;
        }
        let (id, going) = (followup.id, self.sends_first());
        let name = if going == Some(id) { "Stopping" } else { "Stop and send" };
        let waits = going.is_some() || self.is_switching() || self.is_stopping();
        let about = format!("Stops what {} does now, and sends this", words::speaker(session.agent));
        let button = small_button("stop-and-send", name, cx)
            .disabled(waits || self.is_busy() && !self.runs(id))
            .on_click(cx.listener(move |this, _, window, cx| this.stop_and_send(id, window, cx)));
        Some(
            parts::starts(button, IconName::ArrowUp, going == Some(id) || self.runs(id))
                .tooltip(about)
                .into_any_element(),
        )
    }

    fn followup(
        &self,
        ix: usize,
        whole: &Whole,
        goes: Option<Result<(), Notice>>,
        held: Option<Notice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row, count) = (self.row(ix, whole, goes), whole.count);
        let (id, lift) = (row.followup.id, self.lift.as_ref());
        // Nothing moves in its place, so the row under the pointer stays the same.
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
        // What the person can do about it goes before.
        let held = match &row.starts {
            Some(starts) if held.as_ref().is_none_or(|held| held.step.is_none()) => Some(starts.clone()),
            _ => held,
        };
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
            .children(self.small.read(cx).row(&row.followup.text, cx).map(first))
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
        if row.lifted { deferred(slot).into_any_element() } else { slot.into_any_element() }
    }

    pub(super) fn tray(
        &mut self,
        question: Option<AnyElement>,
        held: Option<Notice>,
        told: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let count = self.queue.len();
        self.places.resize(count, Bounds::default());
        let ids: std::collections::HashSet<_> = self.queue.iter().map(|f| f.id).collect();
        self.rows.retain(|id, _| ids.contains(id));
        for followup in &self.queue {
            self.rows.entry(followup.id).or_insert_with(|| cx.focus_handle());
        }
        if self.lift.as_ref().is_some_and(|lift| {
            !cx.has_active_drag() || self.queue.get(lift.from).is_none_or(|f| f.id != lift.id || !queue::movable(f))
        }) {
            self.lift = None;
        }
        let reached = self.queue.iter().position(|f| self.rows[&f.id].contains_focused(window, cx));
        let id = reached.map(|ix| self.queue[ix].id);
        if let Some(ix) = reached.filter(|_| id != self.reached && window.last_input_was_keyboard()) {
            self.scroll.scroll_to_item(ix);
        }
        self.reached = id;
        let waits = self.queue.iter().position(|f| f.failed.is_none() && !f.sending);
        let mode = self.mode_now();
        let goes: Vec<_> = self.queue.iter().map(|f| self.goes_with(f, mode.as_deref())).collect();
        let first = goes.iter().position(|goes| matches!(goes, Some(Ok(()))));
        let enters = self.enter_row(&goes);
        let whole = Whole { count, movable: self.queue.iter().filter(|f| queue::movable(f)).count(), first, enters };
        // Only the rows within a height of the list from what shows are built, and the others keep the height that they had: with
        // some hundred follow-ups, building each one made every frame slow (issue 127). The rows beyond the edges let the
        // keyboard go on.
        let seen = self.scroll.bounds();
        let rows: Vec<_> = (goes.into_iter().enumerate())
            .map(|(ix, goes)| {
                let (id, place) = (self.queue[ix].id, self.places[ix]);
                let near = place.size.height.is_zero()
                    || seen.size.height.is_zero()
                    || (place.bottom() > seen.top() - seen.size.height
                        && place.top() < seen.bottom() + seen.size.height);
                let row = if near || self.reached == Some(id) || self.lift.as_ref().is_some_and(|lift| lift.id == id) {
                    let held = held.clone().filter(|_| waits == Some(ix));
                    self.followup(ix, &whole, goes, held, window, cx)
                } else {
                    div().h(place.size.height).into_any_element()
                };
                let this = cx.entity().downgrade();
                div().w_full().flex_none().child(row).on_prepaint(move |bounds, _, cx| {
                    drop(this.update(cx, |this, _| this.places.get_mut(ix).map(|place| *place = bounds)))
                })
            })
            .collect();
        // What the agent asks comes first, and needs the room.
        let share = theme::QUEUE_SHARE / if question.is_some() { 2. } else { 1. };
        let list = v_flex()
            .id("queue")
            .role(Role::List)
            .aria_label("Follow-ups")
            .max_h(theme::QUEUE.min(window.viewport_size().height * share))
            .overflow_y_scroll()
            // Inside, so that a row that is cut off goes on behind the edges.
            .p(theme::TIGHT)
            .track_scroll(&self.scroll)
            .children(rows)
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Lifted>, _, cx| this.drag(event.event.position.y, cx)),
            )
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.drop_lifted(window, cx)));
        let said = LiveRegion::new("moved", self.said.clone()).absolute().size_0().overflow_hidden();
        (count > 0 || told.is_some() || question.is_some()).then(|| {
            shelf(cx)
                .children(question)
                .children((count > 0).then(|| {
                    div().relative().child(list).child(parts::fades(&self.scroll, theme::tray(cx.theme()), px(0.)))
                }))
                .children(told)
                .child(said)
        })
    }
}

/// An open session of these takes nothing after a stop until its person writes there, see `facts::waits_there`, where
/// AgentMind does not run it. Then "Stop and send" would only stop.
fn takes_after_stop(session: &Session) -> bool {
    session.closed || session.ours || !matches!(session.agent, Some(Agent::Claude | Agent::Codex))
}

/// Why a follow-up was not delivered, in the words of its row.
pub fn refusal(why: &str, session: &Session) -> String {
    let there = session.computer.as_deref().and_then(|device| words::trust_there(why, device, "send this again"));
    words::elsewhere(why, session).unwrap_or_else(|| words::refusal(there.as_deref().unwrap_or(why)))
}
