//! Finds computers on the same network, and connects two of them: one shows a code, and a person types it on the other.

mod code;
mod find;
mod look;
mod talk;

use crate::{Team, clean_name};
use agentmind::store::held;
#[cfg(test)]
pub(crate) use code::Half;
#[cfg(test)]
pub(crate) use find::{Finder, Names, way};
pub(crate) use find::{MAX_SEEN, Seen};
use iroh::endpoint::VarInt;
pub(crate) use look::MAX_CALLS;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(test)]
pub(crate) use talk::Turn;
use tokio::sync::mpsc;

pub(crate) const NEARBY: &[u8] = b"agentmind/nearby/2";

pub(crate) const MAX_ROWS: usize = 20;

/// Each wrong code can be a guess of a stranger, with a chance of one in a million.
pub(crate) const MAX_TRIES: usize = 3;
pub(crate) const WRONG: VarInt = VarInt::from_u32(1);
pub(crate) const BUSY: VarInt = VarInt::from_u32(2);
pub(crate) const TOO_LONG: VarInt = VarInt::from_u32(3);
pub(crate) const NOT_JOINED: VarInt = VarInt::from_u32(4);

/// How long things may take. Tests take shorter ones.
#[derive(Clone, Copy)]
pub(crate) struct Times {
    pub(crate) visible: Duration,
    /// For a person who has to type the code, each time.
    pub(crate) person: Duration,
    /// For the other computer to join. It tries three times, with 20 seconds each.
    pub(crate) join: Duration,
}

const TIMES: Times =
    Times { visible: Duration::from_secs(10 * 60), person: Duration::from_secs(2 * 60), join: Duration::from_secs(90) };

/// What a person sees while looking for computers on the same network.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Nearby {
    pub step: Step,
    /// In the order in which they were found.
    pub found: Vec<Found>,
    /// There are more computers than `found` shows.
    pub full: bool,
    /// The system is known to keep messages from AgentMind. It may still find others and be found.
    pub blocked: bool,
    /// Set once this computer looks no longer, and why. `step` still shows how the last attempt ends.
    pub over: Option<Over>,
}

/// A computer that looks too.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Names it for `connect`. It changes each time that computer looks.
    pub id: String,
    /// What it calls itself, with its digits hidden. Nothing has proved that the name is true.
    pub name: String,
    /// The team already has a computer with this name.
    pub same_name: bool,
}

/// How far connecting to one of them is. Only one is connected at a time.
#[derive(Debug, Default, Clone, PartialEq)]
pub enum Step {
    /// Nobody is being connected.
    #[default]
    Looking,
    /// Waits for the computer with this id to show a code.
    Calling(String),
    /// That computer shows a code, and `code` takes it here.
    Typing {
        /// How many computers the team of this one has, with this one. 1 is no team.
        here: usize,
        there: usize,
        /// How many computers this one ever removed. They will be out of the other team too.
        removed: usize,
        /// How many wrong codes were typed in this attempt.
        wrong: usize,
    },
    /// Another computer called, and the person there types the code that this one shows. The name of that computer is not
    /// told: it could hold another code, written in words.
    Showing { code: String, here: usize, there: usize, removed: usize },
    /// The code was right. From here on it finishes by itself, also when the page is closed.
    Connecting,
    /// Both are in one team now.
    Connected {
        /// The names of computers that dropped out of the team, because the other side had removed them.
        dropped: Vec<String>,
    },
    /// Stays until the next attempt or `cancel`, as `Connected` does.
    Failed(Why),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// The code was wrong too often.
    WrongCode,
    NoAnswer,
    /// It is connecting with somebody already.
    Busy,
    /// The other computer cancelled or left before the code was right.
    Stopped,
    /// Nobody typed the code for two minutes.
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
    /// Three codes were wrong.
    Attempts,
    /// This computer cannot look for others. The reason, as a sentence.
    Broken(String),
}

/// Looks for computers, and is seen by them, for ten minutes or until this is dropped. An attempt with the right code
/// goes on after that. Nothing here waits, so the window can call all of it.
pub struct Looking {
    team: Arc<Team>,
    shown: Arc<Shown>,
    presses: mpsc::UnboundedSender<Press>,
}

enum Press {
    Connect(String),
    Code(String),
    Cancel,
}

impl Looking {
    pub fn now(&self) -> Nearby {
        let mut now = held(&self.shown.now).clone();
        if let Step::Connected { dropped } = &mut now.step {
            // The two tell each other about removals just after they connected.
            dropped.clone_from(&held(&self.team.dropped));
        }
        if self.presses.is_closed() {
            // Team sync ended here, and its tasks with it.
            now.over = Some(Over::Broken("The connection to the team was started again. Look once more.".into()));
            if !matches!(now.step, Step::Looking | Step::Connected { .. } | Step::Failed(_)) {
                now.step = Step::Failed(Why::NotJoined(
                    "AgentMind was interrupted. Try again if the other computer is not in the list of your team."
                        .into(),
                ));
            }
        }
        now
    }

    /// Calls a computer from the list.
    pub fn connect(&self, id: &str) {
        self.press(Press::Connect(id.into()));
    }

    /// The digits that the other computer shows. A space between them does not matter.
    pub fn code(&self, code: &str) {
        self.press(Press::Code(code.chars().filter(char::is_ascii_digit).collect()));
    }

    /// Ends an attempt before the code was right, or puts away how the last one ended.
    pub fn cancel(&self) {
        self.press(Press::Cancel);
    }

    fn press(&self, press: Press) {
        // It fails only when looking is over, and `now` says that.
        let _ = self.presses.send(press);
    }
}

/// How others see the name of this computer while it looks. Somebody could put the digits that a person expects into a
/// name, so a name with four or more shows none. The page puts names in quotation marks, so they have none either.
pub fn shown_name(name: &str) -> String {
    let quotes = |c| matches!(c, '"' | '“' | '”' | '„' | '‟' | '«' | '»' | '″' | '〝' | '〞' | '〟' | '＂');
    let name = clean_name(&agentmind::secrets::clean(&name.replace(quotes, "")));
    if name.chars().filter(|c| c.is_numeric()).count() < 4 { name } else { name.replace(char::is_numeric, "#") }
}

/// What the person sees, and what the attempts have already given away.
#[derive(Default)]
struct Shown {
    now: Mutex<Nearby>,
    /// How often another computer could check a guess of the code. One that was right does not count.
    guesses: AtomicUsize,
}

impl Shown {
    fn step(&self, step: Step) {
        held(&self.now).step = step;
    }

    fn connecting(&self) -> bool {
        held(&self.now).step == Step::Connecting
    }

    /// No further guess is allowed.
    fn used_up(&self) -> bool {
        self.guesses.load(Ordering::SeqCst) >= MAX_TRIES
    }
}
