//! The page Needs you: every session that asks the person, with one card chosen for the keyboard.

use crate::board::{Column, columns};
use crate::graph::Session;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a card that became chosen by itself, or that asks something new, takes no key: time to see it.
pub const SEE: Duration = Duration::from_millis(500);

/// The same sessions, in the same order, as the board's column Needs you of all projects.
pub fn asking(sessions: &[Arc<Session>], now: i64) -> Vec<Arc<Session>> {
    let [needs, ..] = columns(sessions, None, true, now);
    needs
}

/// How many they are, for the row of the sidebar.
pub fn count(sessions: &[Arc<Session>]) -> usize {
    sessions.iter().filter(|s| Column::of(s) == Column::NeedsYou).count()
}

/// Which card has the keyboard, and since when it may take a key.
#[derive(Default, Debug)]
pub struct Chosen {
    pub id: Option<String>,
    /// What it asked when the person last saw it.
    asks: Option<String>,
    until: Option<Instant>,
}

impl Chosen {
    /// The person chose it with a key or a click, or `wait` when they only came to the page.
    pub fn choose(&mut self, id: Option<String>, asks: Option<String>, wait: Option<Instant>) {
        (self.id, self.asks, self.until) = (id, asks, wait.map(|now| now + SEE));
    }

    /// The cards changed: `old` and `new` in their order. A card that came never becomes the chosen one, and the
    /// chosen one stays. When it went, the next one that was there before takes its place, and waits.
    pub fn follow(&mut self, old: &[String], new: &[String], now: Instant) {
        let Some(id) = &self.id else { return };
        if new.contains(id) {
            return;
        }
        let at = old.iter().position(|one| one == id).unwrap_or(old.len());
        let stayed = |one: &&String| new.contains(one);
        let next = old[at..].iter().find(stayed).or_else(|| old[..at].iter().rev().find(stayed));
        (self.id, self.asks) = (next.cloned(), None);
        self.until = next.map(|_| now + SEE);
    }

    /// What the chosen card asks now. Something else than before waits to be seen.
    pub fn asks(&mut self, asks: Option<&str>, now: Instant) {
        if self.asks.as_deref() != asks {
            self.asks = asks.map(str::to_string);
            self.until = Some(now + SEE);
        }
    }

    pub fn takes_keys(&self, now: Instant) -> bool {
        self.id.is_some() && self.until.is_none_or(|until| now >= until)
    }
}

#[cfg(test)]
mod tests;
