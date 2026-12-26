//! The marks at the left of a conversation: one short line for each question, with a card that says what it was.

use super::transcript::{Moved, Transcript};
use super::{Down, Open, Shared, Up, secret};
use crate::theme::{self, Mark};
use agentmind_desktop::graph::Question;
use agentmind_desktop::marks;
use gpui_kit::base::ElementExt as _;
use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const MOTION: Duration = Duration::from_millis(120);

pub struct Marks {
    shared: Shared,
    transcript: Entity<Transcript>,
    session: Option<String>,
    questions: Vec<Question>,
    /// The question in view, and whether only its answer is.
    here: Option<usize>,
    passed: bool,
    /// How far the column is scrolled, in marks.
    scroll: f32,
    /// The height of the pointer in the window, while it is on the column.
    pointer: Option<Pixels>,
    /// Where the arrow keys are.
    cursor: Option<usize>,
    /// What the card says, also while it fades away.
    card: usize,
    /// The page they lie on, as it was drawn last.
    page: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    task: Task<()>,
    _watch: Subscription,
}

impl Marks {
    pub fn new(shared: Shared, transcript: Entity<Transcript>, cx: &mut Context<Self>) -> Self {
        let watch = cx.subscribe(&transcript, |this, _, _: &Moved, cx| {
            this.cursor = None;
            this.look(cx);
        });
        Self {
            shared,
            transcript,
            session: None,
            questions: Vec::new(),
            here: None,
            passed: false,
            scroll: 0.,
            pointer: None,
            cursor: None,
            card: 0,
            page: Rc::default(),
            focus: cx.focus_handle().tab_stop(true),
            task: Task::ready(()),
            _watch: watch,
        }
    }

    pub fn open(&mut self, session: String, cx: &mut Context<Self>) {
        self.session = Some(session);
        self.questions.clear();
        self.here = None;
        self.passed = false;
        self.scroll = 0.;
        self.pointer = None;
        self.cursor = None;
        self.refresh(cx);
        cx.notify();
    }

    /// Reads what was asked since. The task is dropped when another session opens.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let (Some(session), backend) = (self.session.clone(), self.shared.backend.clone()) else { return };
        let from = self.questions.last().map(|q| q.key);
        self.task = cx.spawn(async move |this, cx| {
            let new = cx.background_spawn(async move { backend.questions(&session, from) }).await;
            let _ = this.update(cx, |this, cx| match new {
                Ok(new) => {
                    marks::grow(&mut this.questions, new);
                    this.look(cx);
                }
                Err(e) => eprintln!("agentmind: could not read the questions: {e}"),
            });
        });
    }

    /// Moves to the question before or after the one in view.
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(ix) = marks::step(self.questions.len(), self.here, self.passed, by) {
            self.jump(ix, cx);
        }
    }

    fn jump(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(key) = self.questions.get(ix).map(|q| q.key) else { return };
        // Known at once, so that the next step goes on from here.
        (self.here, self.passed) = (Some(ix), false);
        self.follow(ix);
        self.transcript.update(cx, |transcript, cx| transcript.jump(key, cx));
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let seen = self.transcript.read(cx).seen();
        // A question that was just asked may not be in the list yet.
        self.here = marks::here(&self.questions, seen).or(self.here);
        self.passed = seen.passed;
        self.here.inspect(|&ix| self.follow(ix));
        cx.notify();
    }

    /// Never moves a mark away from under the pointer.
    fn follow(&mut self, ix: usize) {
        if self.pointer.is_none() {
            self.scroll = marks::show(ix, self.scroll, self.fit(), self.questions.len());
        }
    }

    /// How many marks fit. A card at either end still stays on the page.
    fn fit(&self) -> f32 {
        let room = (self.page.get().size.height - theme::HEADER * 2.).min(theme::MARKS).max(px(0.));
        (room / theme::MARK_STEP).floor().min(self.questions.len() as f32)
    }

    /// There is room beside the text for the longest mark, and more than one place to go.
    fn shown(&self) -> bool {
        let beside = (self.page.get().size.width - theme::MEASURE) / 2.;
        self.questions.len() > 1 && beside >= theme::MARKS_WIDTH && self.fit() > 0.
    }

    /// Where the column starts on the page.
    fn top(&self) -> Pixels {
        ((self.page.get().size.height - theme::MARK_STEP * self.fit()) / 2.).round()
    }

    fn pointed(&self) -> Option<usize> {
        let below = self.pointer? - self.page.get().top() - self.top();
        let ix = (below / theme::MARK_STEP + self.scroll).max(0.) as usize;
        Some(ix.min(self.questions.len().checked_sub(1)?))
    }

    /// The mark with the card: under the pointer, or where the keyboard is.
    fn active(&self, window: &Window) -> Option<usize> {
        let keyboard = self.focus.is_focused(window) && window.last_input_was_keyboard();
        self.pointed().or_else(|| keyboard.then(|| self.cursor.or(self.here).unwrap_or(0)))
    }

    fn move_by(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        let last = self.questions.len().saturating_sub(1);
        self.pointer = None;
        let ix = self.active(window).unwrap_or(last).saturating_add_signed(by).min(last);
        self.cursor = Some(ix);
        self.follow(ix);
        cx.notify();
    }

    fn mark(&self, ix: usize, active: Option<usize>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let question = &self.questions[ix];
        let rest = theme::MARK_LENGTHS.len() - 1;
        let away = active.map_or(rest, |active| active.abs_diff(ix).min(rest));
        let length = transition(
            ElementId::from(("mark", question.key as u64)),
            theme::MARK_LENGTHS[away],
            Transition::new(MOTION),
            window,
            cx,
        );
        let (pointed, here) = (active == Some(ix), self.here == Some(ix));
        let color = theme::mark(
            cx.theme(),
            if pointed {
                Mark::Pointed
            } else if here {
                Mark::Here
            } else {
                Mark::Other
            },
        );
        div()
            .id(("question", question.key as u64))
            .role(Role::ListBoxOption)
            .aria_label(question.ask.clone())
            .aria_description(question.answer.clone())
            .aria_position_in_set(ix + 1)
            .aria_size_of_set(self.questions.len())
            .aria_selected(here)
            .when(pointed, |d| d.aria_active_descendant())
            .h(theme::MARK_STEP)
            .w_full()
            .flex()
            .items_center()
            .child(div().h(theme::MARK_LINE).w(length).bg(color))
            .on_click(cx.listener(move |this, _, _, cx| this.jump(ix, cx)))
            .into_any_element()
    }

    fn card(&self, question: &Question, cx: &App) -> Div {
        let theme = cx.theme();
        v_flex()
            .w(theme::CARD_WIDTH)
            .p(theme::CLOSE)
            .gap(theme::TIGHT)
            .rounded(theme::CARD_RADIUS)
            .bg(theme.popover)
            .border_1()
            .border_color(theme.foreground.opacity(0.08))
            .shadow_lg()
            .text_size(theme::BODY)
            .line_height(theme::CARD_LINE)
            .child(div().text_color(theme.foreground).child(secret::line("asked", &question.ask, cx)))
            .when(!question.answer.is_empty(), |d| {
                d.child(div().text_color(theme.muted_foreground).child(secret::lines(
                    "answer",
                    &question.answer,
                    3,
                    cx,
                )))
            })
    }
}

impl Render for Marks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page, this) = (self.page.clone(), cx.entity());
        let whole = div().size_full().relative().on_prepaint(move |bounds, window, _| {
            if page.replace(bounds) != bounds {
                window.on_next_frame(move |_, cx| this.update(cx, |this, cx| this.look(cx)));
            }
        });
        if !self.shown() {
            return whole;
        }
        let (count, fit) = (self.questions.len(), self.fit());
        self.scroll = marks::within(self.scroll, fit, count);
        let active = self.active(window);
        self.card = active.unwrap_or(self.card).min(count - 1);
        let top = self.top();
        let from_top = move |ix: usize, scroll: f32| theme::MARK_STEP * (ix as f32 - scroll);

        let drawn = marks::drawn(self.scroll, fit, count);
        let rows = div().absolute().left(theme::APART).right_0().top(from_top(drawn.start, self.scroll));
        let rows = rows.children(drawn.map(|ix| self.mark(ix, active, window, cx)).collect::<Vec<_>>());
        // The page itself comes back over the marks where there are more of them.
        let page = cx.theme().background;
        let fade = |angle: f32| {
            div().absolute().left_0().right_0().h(theme::MARKS_FADE).bg(linear_gradient(
                angle,
                linear_color_stop(page.opacity(0.), 0.),
                linear_color_stop(page, 1.),
            ))
        };
        let column = div()
            .id("marks")
            .role(Role::ListBox)
            .aria_label("Your questions")
            .key_context("Cards")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, window, cx| this.move_by(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Down, window, cx| this.move_by(1, window, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| {
                if let Some(ix) = this.active(window) {
                    this.jump(ix, cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let was = this.pointed();
                this.pointer = Some(event.position.y);
                if this.pointed() != was {
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                if !on {
                    this.pointer = None;
                    this.here.inspect(|&ix| this.follow(ix));
                    cx.notify();
                }
            }))
            // The keyboard stays where the person writes.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(count as f32 > fit, |d| {
                // It covers the conversation, which would take the wheel first. Without more marks the wheel goes on to it.
                d.occlude().on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                    let by = event.delta.pixel_delta(theme::MARK_STEP).y / theme::MARK_STEP;
                    this.scroll = marks::within(this.scroll - by, fit, count);
                    cx.stop_propagation();
                    cx.notify();
                }))
            })
            .absolute()
            .left_0()
            .top(top)
            .w(theme::MARKS_WIDTH)
            .h(theme::MARK_STEP * fit)
            .overflow_hidden()
            .child(rows)
            .when(self.scroll > 0., |d| d.child(fade(0.).top_0()))
            .when(self.scroll < count as f32 - fit, |d| d.child(fade(180.).bottom_0()));

        let seen = transition("card", if active.is_some() { 1. } else { 0. }, Transition::new(MOTION), window, cx);
        let card = (seen > 0.).then(|| {
            // Its middle is at the mark, however many lines it has.
            let middle = top + from_top(self.card, self.scroll) + theme::MARK_STEP / 2.;
            let place = div()
                .absolute()
                .left(theme::MARKS_WIDTH)
                .top(middle - theme::HEADER)
                .h(theme::HEADER * 2.)
                .flex()
                .items_center();
            deferred(place.opacity(seen).child(self.card(&self.questions[self.card], cx)))
        });
        whole.child(column).children(card)
    }
}
