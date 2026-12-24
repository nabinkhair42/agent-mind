//! Finds computers on the same network, and lets two people connect theirs by comparing six digits.

use crate::{Res, Team};
use std::sync::Arc;

/// What a person sees while looking for computers on the same network.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Nearby {
    pub step: Step,
    /// In the order in which they were found.
    pub found: Vec<Found>,
    /// There are more computers than `found` shows.
    pub full: bool,
    /// Set once this computer looks no longer, and why. `step` still shows how the last attempt ends.
    pub over: Option<Over>,
}

/// A computer that looks too.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Names it for `connect` and `compare`. It changes each time that computer looks.
    pub id: String,
    /// What it calls itself, with its digits hidden. Nothing has proved that the name is true.
    pub name: String,
    /// It pressed Connect, and waits for Compare here.
    pub calls: bool,
    /// The team already has a computer with this name.
    pub same_name: bool,
}

/// How far connecting to one of them is. Only one is connected at a time.
#[derive(Debug, Default, Clone, PartialEq)]
pub enum Step {
    /// Nobody is being connected.
    #[default]
    Looking,
    /// Waits until Compare is pressed on the computer with this id.
    Calling(String),
    /// Both people compare the digits. Nothing in here is a text from the other side.
    Comparing {
        digits: String,
        /// How many computers the team of this one has, with this one. 1 is no team.
        here: usize,
        there: usize,
        /// How many computers this one ever removed. They will be out of the other team too.
        removed: usize,
    },
    /// "They match" was pressed here, and not yet there.
    Confirmed,
    /// Both confirmed. From here on it finishes by itself, also when the page is closed.
    Connecting,
    /// Both are in one team now.
    Connected {
        /// The names of computers that dropped out of the team, because the other side had removed them.
        dropped: Vec<String>,
    },
    /// Stays until the next `connect`, `compare` or `cancel`, as `Connected` does.
    Failed(Why),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// "They don't match" was pressed here.
    Differs,
    /// It was pressed on the other computer.
    DiffersThere,
    NoAnswer,
    /// Too many wait there already.
    Busy,
    /// The other computer cancelled or left before both had confirmed.
    Stopped,
    /// Nobody pressed a button for two minutes.
    TooLong,
    OtherVersion,
    /// The other computer was to join this team and did not. Its screen says why.
    NotJoinedThere,
    /// This computer was to join. The whole text for the person.
    NotJoined(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Over {
    /// Ten minutes have passed.
    Time,
    /// Three comparisons ended without a match.
    Attempts,
    /// This computer cannot look for others. The reason, as a sentence.
    Broken(String),
}

/// Looks for computers, and is seen by them, for ten minutes or until this is dropped. An attempt that both people
/// confirmed goes on after that. Nothing here waits, so the window can call all of it.
pub struct Looking {}

impl Looking {
    pub fn now(&self) -> Nearby {
        Nearby::default()
    }

    /// Calls a computer from the list.
    pub fn connect(&self, _id: &str) {}

    /// Starts to compare with a computer that calls.
    pub fn compare(&self, _id: &str) {}

    /// Whether the digits are the same on both computers.
    pub fn answer(&self, _same: bool) {}

    /// Ends an attempt that not both have confirmed, or puts away how the last one ended.
    pub fn cancel(&self) {}
}

impl Team {
    /// Shows this computer to everyone on the same network, and finds those that look too.
    pub async fn look_nearby(self: &Arc<Self>) -> Res<Looking> {
        Ok(Looking {})
    }
}

/// How others see the name of this computer while it looks.
pub fn shown_name(name: &str) -> String {
    name.into()
}
