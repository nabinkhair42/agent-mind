//! What an agent does at this moment. It is for the page on screen only: it stays in memory and never gets into the
//! graph. Every source, a transcript that grows or an agent's own stream, tells the same few things ([`Did`]), and a
//! [`Turn`] makes one picture of them ([`Live`]).

mod told;
mod turn;

use crate::models::is_id;
use crate::steps::{self, Kind, Step};
use crate::store::{BODY, clean_body};
use crate::todo::{self, Todo};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
pub use told::{permission, told, uses};
pub use turn::Turn;

/// One thing a source tells. An `id` is the source's own, and texts are as they come: `Turn` cleans them.
#[derive(Clone, PartialEq, Debug)]
pub enum Did {
    /// Nothing runs, and nothing told before counts. A stream begins with this, also after its connection was lost.
    Rested,
    Began,
    /// The agent's name for the turn that runs, told only when AgentMind can stop it by that name.
    Turn(String),
    /// What the agent's own window shows while it works, with its three dots.
    Word(String),
    /// `more` adds to the text of the same id, and otherwise this is all of it.
    Thinks {
        id: String,
        text: String,
        more: bool,
    },
    Says {
        id: String,
        text: String,
        more: bool,
    },
    /// It thought this, and for so many milliseconds. A second one with the same id adds what the first did not know.
    Thought {
        id: String,
        text: String,
        ms: Option<i64>,
    },
    /// It uses a tool, see `steps::tool`. The same id again says it better.
    Uses {
        id: String,
        kind: Kind,
        about: String,
    },
    /// It waits for the person.
    Asks(String),
    /// The same, and this is what it wants to do.
    Wants(Permission),
    /// The thought, the words, the tool or the question with this id is over.
    Ends(String),
    /// The same for a tool that failed, with what it printed.
    Fails {
        id: String,
        output: String,
    },
    /// The real end of the turn.
    Over,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Doing {
    /// It works, and nothing says what it does.
    Works,
    /// With the title of the thought, or empty.
    Thinks(String),
    /// What it is about can be empty.
    Uses(Kind, String),
    /// It waits for this many agents.
    Agents(usize),
    /// It waits for the person.
    Asks,
}

/// Everything here went through the secret filter.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    /// None while it does not work.
    pub doing: Option<Doing>,
    /// What it thinks, without the title. Empty when the agent keeps it to itself.
    pub thought: String,
    /// What it did since its last words, and what still runs.
    pub steps: Vec<Now>,
    /// Its last words came after these steps, or come now. They go into the conversation together.
    pub told: bool,
    /// What it says and the conversation does not have yet. Some of it can be there already.
    pub words: Vec<String>,
    /// When the turn began, in seconds since 1970.
    pub since: Option<i64>,
    /// How many seconds of that it waited for the person.
    pub waited: i64,
    /// What names the running turn for a stop. None when it cannot be stopped from AgentMind.
    pub turn: Option<String>,
    /// What it asks the person at this moment, when the agent tells it.
    pub permission: Option<Permission>,
    /// What the agent itself says while it works, such as "Calculating…". Empty when it says nothing.
    pub word: String,
    /// What it has to do in this turn, when it keeps a list. Empty for a computer with an older AgentMind.
    pub todos: Vec<Todo>,
    /// Why nobody can say more, as a sentence. Only for a session on another computer.
    pub note: String,
}

/// A question of an agent that waits for the person: whether it may use a tool, or one that needs words.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Permission {
    pub id: String,
    /// It can be allowed or denied from here.
    pub open: bool,
    /// It needs an answer in words, or a look at a plan.
    pub question: bool,
    pub kind: Kind,
    /// The file or the name of the tool, on one line.
    pub about: String,
    /// All that would happen: the command, or everything that the tool gets.
    pub text: String,
}

impl Permission {
    /// Without secrets. Nobody can allow from here what does not fit, because they would not see all of it.
    fn checked(self) -> Self {
        let open = self.open && is_id(&self.id) && self.text.chars().count() <= BODY;
        Self { open, about: line(&self.about), text: clean_body(&self.text), ..self }
    }
}

/// The most steps and texts that are taken from another computer.
pub const MOST_STEPS: usize = 2000;
const MOST_WORDS: usize = 100;

impl Live {
    /// What another computer sent, as far as it is believed here: through this computer's secret filter, and never long.
    pub fn checked(self, now: i64) -> Self {
        let doing = self.doing.map(|doing| match doing {
            Doing::Thinks(title) => Doing::Thinks(line(&title)),
            Doing::Uses(kind, about) => Doing::Uses(kind, line(&about)),
            other => other,
        });
        Self {
            doing,
            thought: clean_body(&self.thought),
            steps: self
                .steps
                .into_iter()
                .take(MOST_STEPS)
                .map(|now| Now { step: steps::checked(now.step), ..now })
                .collect(),
            told: self.told,
            words: self.words.iter().take(MOST_WORDS).map(|text| clean_body(text)).collect(),
            since: self.since.map(|since| since.clamp(0, now)),
            waited: self.waited.clamp(0, now),
            turn: self.turn.filter(|turn| is_id(turn)),
            permission: self.permission.map(Permission::checked),
            word: line(&self.word),
            todos: todo::checked(&self.todos),
            note: String::new(),
        }
    }
}

/// Without secrets, on one line and never long.
fn line(text: &str) -> String {
    steps::checked(Step::new(Kind::Used, text)).text
}

/// A step of the turn that runs.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Now {
    pub step: Step,
    pub runs: bool,
}

/// Longer than a tool runs while the session itself waits. Without this, an agent that was cut off would work forever.
pub const LONGEST_TOOL: i64 = 60 * 60;

/// The time in seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

/// The same for a time as agents write it, such as `2026-01-02T03:04:05.000Z`.
pub fn seconds(at: &str) -> Option<i64> {
    thread_local!(static CLOCK: Option<Connection> = Connection::open_in_memory().ok());
    CLOCK.with(|clock| {
        clock.as_ref()?.prepare_cached("SELECT unixepoch(?1)").ok()?.query_row([at], |row| row.get(0)).ok()?
    })
}

#[cfg(test)]
mod tests;
