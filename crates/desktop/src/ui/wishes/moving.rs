//! A card goes to another place under the pointer, as a row of the queue does, and the others make room.

use super::Column;
use gpui_kit::*;

pub(super) struct Lift {
    pub(super) id: String,
    from: usize,
    to: usize,
    /// Where in the card the pointer holds it, and how far it is from its place.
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

/// The card itself moves in the column, so nothing is drawn beside the pointer.
pub(super) struct Lifted;

impl Render for Lifted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Column {
    pub(super) fn lift(&mut self, id: String, grab: Pixels, cx: &mut Context<Self>) {
        let Some(from) = self.place_of(&id, cx) else { return };
        // Another one can have come since the column was drawn.
        let Some(height) = self.places.get(from).map(|place| place.size.height) else { return };
        self.lift = Some(Lift { id, from, to: from, grab, by: px(0.), height });
        cx.notify();
    }

    pub(super) fn drag(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(lift) = &mut self.lift else { return };
        // Those of the project stand below and keep their place.
        let own = &self.places[..self.own.min(self.places.len())];
        let (Some(first), Some(last)) = (own.first(), own.last()) else { return };
        let Some(home) = own.get(lift.from) else { return };
        lift.by = (y - lift.grab).clamp(first.top(), (last.bottom() - lift.height).max(first.top())) - home.top();
        let middle = home.top() + lift.by + lift.height / 2.;
        lift.to = own.iter().enumerate().filter(|(ix, place)| *ix != lift.from && place.center().y < middle).count();
        // The next one in that direction comes into view, so the way goes on in a long column.
        let ahead = if lift.to < lift.from { lift.to.saturating_sub(1) } else { lift.to + 1 };
        self.scroll.scroll_to_item(ahead.min(own.len() - 1));
        cx.notify();
    }

    pub(super) fn drop_lifted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lift) = self.lift.take() else { return };
        cx.notify();
        if self.place_of(&lift.id, cx) == Some(lift.from) {
            self.put(lift.from, lift.to, window, cx);
        }
    }

    pub(super) fn step(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.selected.as_ref().and_then(|id| self.place_of(id, cx)) else { return };
        let count = self.listed(cx).len();
        if from >= count {
            return;
        }
        let to = if down { Some(from + 1).filter(|to| *to < count) } else { from.checked_sub(1) };
        if let Some(to) = to.filter(|_| !self.shared.wishes.read(cx).moves) {
            self.put(from, to, window, cx);
            self.scroll.scroll_to_item(to);
            self.said = format!("Now {} of {count}", to + 1).into();
        }
    }

    fn put(&self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let mut all = self.listed(cx);
        let id = all.remove(from).wish.id.clone();
        let before = all.get(to).map(|entry| entry.wish.id.clone());
        self.shared.move_wish(id, before, window, cx);
    }
}
