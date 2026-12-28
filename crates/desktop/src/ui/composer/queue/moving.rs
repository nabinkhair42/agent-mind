use super::super::{Composer, Did};
use agentmind_desktop::queue;
use gpui_kit::*;

pub struct Lift {
    pub(super) id: i64,
    pub(super) from: usize,
    to: usize,
    /// Where in the row the pointer holds it, and how far it is from its row.
    grab: Pixels,
    pub(super) by: Pixels,
    height: Pixels,
}

impl Lift {
    pub(super) fn room(&self, ix: usize) -> f32 {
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

/// The row itself moves on the tray, so nothing is drawn beside the pointer.
pub(super) struct Lifted;

impl Render for Lifted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Composer {
    pub(super) fn lift(&mut self, id: i64, grab: Pixels, cx: &mut Context<Self>) {
        let Some(from) = self.queue.iter().position(|f| f.id == id) else { return };
        // Another row can have come since the tray was drawn.
        let Some(height) = self.places.get(from).map(|place| place.size.height) else { return };
        self.lift = Some(Lift { id, from, to: from, grab, by: px(0.), height });
        cx.notify();
    }

    pub(super) fn drag(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(lift) = &mut self.lift else { return };
        let (Some(first), Some(last)) = (self.places.first(), self.places.last()) else { return };
        let Some(home) = self.places.get(lift.from) else { return };
        lift.by = (y - lift.grab).clamp(first.top(), (last.bottom() - lift.height).max(first.top())) - home.top();
        let middle = home.top() + lift.by + lift.height / 2.;
        lift.to =
            self.places.iter().enumerate().filter(|(ix, place)| *ix != lift.from && place.center().y < middle).count();
        // The next row in that direction comes into view, so the way goes on in a long queue.
        let ahead = if lift.to < lift.from { lift.to.saturating_sub(1) } else { lift.to + 1 };
        self.scroll.scroll_to_item(ahead.min(self.places.len() - 1));
        cx.notify();
    }

    pub(super) fn drop_lifted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lift) = self.lift.take() else { return };
        cx.notify();
        if self.queue.get(lift.from).is_some_and(|f| f.id == lift.id) {
            self.place(lift.from, lift.to, window, cx);
        }
    }

    pub(super) fn step(&mut self, id: i64, down: bool, window: &mut Window, cx: &mut Context<Self>) {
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
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::resting;
    use agentmind_desktop::app::Followup;
    use agentmind_desktop::graph::Session;
    use gpui_kit::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn a_row_that_was_not_drawn_yet_cannot_be_lifted(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-lift-{}", std::process::id()));
        let (composer, cx) = resting(&data, Session::default(), cx);
        composer.update(cx, |composer, cx| {
            composer.queue = vec![Followup { id: 1, ..Followup::default() }];
            composer.lift(1, px(0.), cx);
            assert!(composer.lift.is_none());
        });
        let _ = std::fs::remove_dir_all(data);
    }
}
