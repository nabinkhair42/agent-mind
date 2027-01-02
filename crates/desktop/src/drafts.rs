//! What a person wrote, until the agent's own record shows it. The texts that were not sent yet are kept on this
//! computer over a restart, each through the secret filter.

mod before;
mod choices;
mod sent;

use crate::app::{Followup, Pick, Reply, hide, sent_by};
use crate::graph::Agent;
use crate::kept;
use crate::mention;
use crate::pictures::{cleaned, noted, split, taken};
use agentmind_engine::{Folders, attached};
pub use before::before;
use choices::{Chosen, ChosenMode};
pub use sent::{Another, Asked, Known, LONGER, Look, Next, PATIENCE, Pending, Waiting, shown};
use sent::{Sent, Turn};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

const FILE: &str = "drafts.json";
/// Behind the id of a session: the key of the wish that is being written there.
pub const WISH: &str = " wish";
/// The same for a question on the side, which is only here when what was added to it came late.
pub const ASIDE: &str = " aside";
/// In seconds. So long the session's record may say nothing about a message that left, or about another model with it.
const SHOWS: i64 = 120;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Named {
    File(String),
    /// `about` is what is sent about it, once the engine has said it.
    Session {
        id: String,
        #[serde(skip)]
        about: Option<String>,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Mentioned {
    /// The words in the sentence.
    pub name: String,
    pub id: String,
    #[serde(skip)]
    pub about: Option<String>,
}

/// What the sessions in the text are stands below the sentence. `ask` says it for the agent that gets this text. What
/// is known was said for another one, perhaps on another computer, so it only fills in.
pub fn whole(text: &str, named: &[Mentioned], ask: impl Fn(&str) -> Reply<String>) -> Reply<String> {
    named.iter().try_fold(text.to_string(), |text, Mentioned { name, id, about }| {
        let about = ask(id).or_else(|why| about.clone().ok_or(why))?;
        Ok(text + &below(name, &about))
    })
}

fn below(name: &str, about: &str) -> String {
    format!("\n\n{name}\n{about}")
}

fn joined<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    texts.into_iter().filter(|text| !text.trim().is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// To find a message again in the queue and in the agent's own record: without a teammate's name above it, without what the
/// sessions in it are, which only the engine knows, and without its line breaks. The record can cut a long one.
pub fn plain(text: &str) -> Arc<str> {
    let words = sent_by("Follow-up", text).map_or(text, |(_, words)| words);
    let words = mention::sentence(words).trim_start();
    // The engine sends a skill at the start with `$` in place of `/`, so that no agent takes it for a command.
    let words = words.strip_prefix('/').map_or(words.to_string(), |rest| format!("${rest}"));
    hide(split(&noted(&words)).1)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(2000)
        .collect::<String>()
        .into()
}

#[derive(Clone, Debug)]
pub struct Edit {
    pub followup: i64,
    /// Its text in the queue.
    pub whole: String,
    /// What the box showed of it at first.
    pub was: String,
    pub now: String,
}

impl Edit {
    pub fn changed(&self) -> bool {
        !self.now.trim().is_empty() && self.now.trim() != self.was.trim()
    }

    /// The agent took the follow-up before the change was saved. New words are not lost and not sent either: they stand
    /// before the draft that waited, and the person decides.
    fn overtaken(self, failed: bool, draft: &str) -> (String, &'static str) {
        let says = match (self.changed(), failed) {
            (true, false) => {
                "It went out with the old words before you saved your change. Your new text is still here."
            }
            (true, true) => "Sending it failed before you saved your change. Your new text is still here.",
            (false, false) => "It went out before you changed it.",
            (false, true) => "Sending it failed before you changed it.",
        };
        let new = if self.changed() { self.now.as_str() } else { "" };
        (joined([new, draft]), says)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Drafts {
    /// By session, and a new task by a key of its own.
    texts: BTreeMap<String, String>,
    /// What the person was writing when they went back to an earlier message and changed that, with its time. By the same
    /// keys, the latest last.
    aside: BTreeMap<String, Vec<(i64, String)>>,
    /// By their words in a sentence. A draft that comes back shows its files and sessions as before.
    pub named: BTreeMap<String, Named>,
    chosen: BTreeMap<String, Chosen>,
    modes: BTreeMap<String, ChosenMode>,
    /// By session: the mode that its turn began with and since when, until the record shows it. Apart from what was chosen
    /// after that.
    #[serde(skip)]
    turned: BTreeMap<String, (String, i64)>,
    /// By session: who began it from this window, in place of another agent.
    #[serde(skip)]
    came: BTreeMap<String, Another>,
    /// By session: a turn that somebody else begins from this window.
    #[serde(skip)]
    turns: BTreeMap<String, Turn>,
    /// By session: what was chosen here, or taken back (false), and the engine does not know yet.
    #[serde(skip)]
    pub picks: Vec<(String, Pick, bool)>,
    /// By session: who gets its next text, when that is another agent or another account.
    pub others: BTreeMap<String, Another>,
    /// By session: texts that left the box and were not known to be in the queue when the window closed, with their keys.
    /// After a restart only those that the queue does not have come back into the box, so none goes twice (S1 of
    /// review 103).
    unsent: BTreeMap<String, Vec<(String, String)>>,
    /// By session. The draft waits meanwhile and comes back.
    #[serde(skip)]
    pub edits: BTreeMap<String, Edit>,
    #[serde(skip)]
    sent: BTreeMap<String, Vec<Sent>>,
    /// The sessions whose texts are being brought to the queue.
    #[serde(skip)]
    brings: BTreeSet<String>,
    #[serde(skip)]
    problems: BTreeMap<String, String>,
    /// The text in the box that a problem is about, for one that ends with that text.
    #[serde(skip)]
    about: BTreeMap<String, String>,
    #[serde(skip)]
    count: i64,
    /// The messages of the record that were ours, by their keys. Nothing else of ours can be one of them.
    #[serde(skip)]
    over: BTreeSet<i64>,
    /// How many reads of a queue began, see `Known`.
    #[serde(skip)]
    reads: u64,
}

impl Drafts {
    pub fn load() -> Self {
        Folders::find().map(|folders| kept::read(&folders.data.join(FILE))).unwrap_or_default()
    }

    pub fn save(drafts: &Mutex<Self>) {
        kept::save(FILE, || {
            // The filter is slow for the window, which waits for this lock.
            let now = drafts.lock().unwrap_or_else(PoisonError::into_inner).clone();
            now.kept()
        });
    }

    /// What is saved, and so what a restart finds. Also a text that left the box, until it is safe in the queue.
    pub fn kept(&self) -> Self {
        let keys = self.texts.keys().chain(self.sent.keys());
        // One that begins a session goes to no queue.
        let texts: BTreeMap<_, _> =
            keys.map(|key| (key.clone(), cleaned(self.text(key)))).filter(|(_, text)| !text.is_empty()).collect();
        // One that begins a session goes to no queue, so it always comes back.
        let mut unsent = self.unsent.clone();
        for key in self.sent.keys() {
            let these = self.unsaved(key).map(|s| (s.key.clone(), cleaned(&s.text)));
            unsent.entry(key.clone()).or_default().extend(these);
        }
        unsent.retain(|_, list| !list.is_empty());
        let mut aside = self.aside.clone();
        aside.values_mut().flatten().for_each(|(_, text)| *text = cleaned(text));
        let written = || {
            let unsent = unsent.values().flatten().map(|(_, text)| text);
            texts.values().chain(aside.values().flatten().map(|(_, text)| text)).chain(unsent)
        };
        let named = self.named.iter().filter(|(name, _)| written().any(|text| text.contains(name.as_str())));
        // The one without checks holds only while the window that asked about it is there.
        let modes = self
            .modes
            .iter()
            .filter(|(_, chosen)| !chosen.mode.is_unchecked())
            .map(|(id, chosen)| (id.clone(), chosen.clone()))
            .collect();
        // Also of a text that is on its way there or did not start it, because that comes back into the box.
        let left = |key: &String| self.unsaved(key).find_map(|s| s.start.as_ref()).map(|(another, _)| another);
        let left = self.sent.keys().filter_map(|key| Some((key, left(key)?)));
        let others = left.chain(&self.others).map(|(key, another)| {
            let mode = another.mode.clone().filter(|mode| !mode.is_unchecked());
            (key.clone(), Another { mode, ..another.clone() })
        });
        Self {
            others: others.collect(),
            named: named.map(|(name, what)| (name.clone(), what.clone())).collect(),
            aside,
            texts,
            unsent,
            chosen: self.chosen.clone(),
            modes,
            ..Self::default()
        }
    }

    /// The keys of the texts that were on their way to the queue when the window closed.
    pub fn unsent(&self) -> Vec<String> {
        self.unsent.values().flatten().map(|(key, _)| key.clone()).collect()
    }

    /// `queued` are those of `unsent` that the queue has: they went already, and the others come back into the box.
    pub fn come_back(&mut self, queued: &[String]) {
        for (key, list) in std::mem::take(&mut self.unsent) {
            let back = list.iter().filter(|(one, _)| !queued.contains(one)).map(|(_, text)| text.as_str());
            self.give_back(&key, &joined(back));
        }
    }

    /// Before the engine cleans up old copies: a text that was not sent yet keeps its pictures and files as long as it
    /// is here, as a saved wish does. Every draft counts, in the prompt box of a session, in New task, in an earlier
    /// message that is being changed, in the Side chat and in a wish.
    pub fn keep_files_of_drafts(&self, data: &Path) {
        let unsent = self.unsent.values().flatten().map(|(_, text)| text);
        let written = self.texts.values().chain(self.aside.values().flatten().map(|(_, text)| text)).chain(unsent);
        for (_, copy) in written.flat_map(|text| attached::pack(data, text).map(|(_, files)| files).unwrap_or_default())
        {
            let _ = std::fs::File::options().write(true).open(copy).map(|file| file.set_modified(SystemTime::now()));
        }
    }

    pub fn text(&self, key: &str) -> &str {
        self.texts.get(key).map_or("", String::as_str)
    }

    pub fn write(&mut self, key: &str, text: String) {
        if text.is_empty() {
            self.texts.remove(key);
        } else {
            self.texts.insert(key.into(), text);
        }
    }

    /// The sessions with something in their box, also a wish or a question on the side.
    pub fn with_drafts(&self) -> BTreeSet<String> {
        let id = |key: &String| key.split(' ').next().filter(|id| id.starts_with("session:")).map(String::from);
        self.texts.iter().filter(|(_, text)| !text.trim().is_empty()).filter_map(|(key, _)| id(key)).collect()
    }

    pub fn drop_all(&mut self, ids: &[String]) {
        for id in ids {
            // Also what an edit of one of its messages said, and a wish that was not saved.
            let of = |key: &str| {
                key.strip_prefix(id.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest == WISH || rest == ASIDE || rest.starts_with(" edit "))
            };
            self.texts.retain(|key, _| !of(key));
            self.aside.remove(id);
            self.chosen.remove(id);
            self.modes.remove(id);
            self.turned.remove(id);
            self.turns.remove(id);
            self.came.remove(id);
            self.others.remove(id);
            self.edits.remove(id);
            self.sent.remove(id);
            self.forgive(id);
        }
    }

    /// Another account of the agent of this session, with what is chosen for the next text, also without checks.
    pub fn as_account(&self, key: &str, agent: Agent, account: Option<String>) -> Another {
        let mode = self.mode(key);
        Another { agent, picked: self.chosen(key).unwrap_or_default(), account, mode }
    }

    /// Puts a text back into the box, before what was typed since.
    pub fn give_back(&mut self, key: &str, text: &str) {
        let both = joined([text, self.text(key)]);
        self.write(key, both);
    }

    /// On the line where the person writes, such as the name of a file after `@`, and with a space behind it for the
    /// next word.
    pub fn add_beside(&mut self, key: &str, text: &str) {
        let beside = |now: &str| match now.is_empty() || now.ends_with(char::is_whitespace) {
            true => format!("{now}{text} "),
            false => format!("{now} {text} "),
        };
        match self.edits.get_mut(key) {
            Some(edit) => edit.now = beside(&edit.now),
            None => {
                let whole = beside(self.text(key));
                self.write(key, whole);
            }
        }
    }

    /// For a session that is not on the screen now: for the follow-up that is edited there, or the draft.
    pub fn add_later(&mut self, key: &str, text: &str) {
        match self.edits.get_mut(key) {
            Some(edit) => edit.now = joined([edit.now.as_str(), text]),
            None => self.give_back(key, text),
        }
    }

    pub fn trouble(&mut self, key: &str, why: String) {
        self.about.remove(key);
        self.problems.insert(key.into(), why);
    }

    /// Only for as long as this `text` stands in the box. What failed after it was sent is for `trouble`.
    pub fn remark(&mut self, key: &str, text: String, why: &str) {
        self.trouble(key, why.into());
        self.about.insert(key.into(), text);
    }

    /// What `trouble` said is about the text that stands in the box again.
    pub fn is_about_box(&mut self, key: &str) {
        let text = self.edits.get(key).map_or_else(|| self.text(key), |edit| &edit.now).to_string();
        self.about.insert(key.into(), text);
    }

    pub fn reworded(&mut self, key: &str, now: &str) {
        // The box puts the lines of the pictures to the end.
        if self.about.get(key).is_some_and(|text| taken(text) != taken(now)) {
            self.forgive(key);
        }
    }

    pub fn forgive(&mut self, key: &str) {
        self.about.remove(key);
        self.problems.remove(key);
    }

    pub fn problem(&self, key: &str) -> Option<&String> {
        self.problems.get(key)
    }

    /// Without the quotes below it, so that changing it shows the sentence and its chips. The quotes say which sessions
    /// these are, also after a restart.
    pub fn sentence(&mut self, text: &str) -> String {
        for (id, name) in mention::quoted(text) {
            self.named.entry(name.into()).or_insert_with(|| Named::Session { id: id.into(), about: None });
        }
        mention::sentence(text).into()
    }

    /// Its follow-up left, so the change cannot be saved any more.
    pub fn overtaken(&mut self, key: &str, queue: &[Followup]) -> bool {
        let late = self.edits.get(key).is_some_and(|edit| !queue.iter().any(|f| f.id == edit.followup && f.editable));
        let Some(edit) = self.edits.get(key).filter(|_| late).cloned() else { return false };
        self.edits.remove(key);
        let failed = queue.iter().any(|f| f.id == edit.followup && f.failed.is_some());
        let (text, says) = edit.overtaken(failed, self.text(key));
        self.write(key, text);
        self.trouble(key, says.into());
        true
    }
}

#[cfg(test)]
mod orders;
#[cfg(test)]
mod tests;
