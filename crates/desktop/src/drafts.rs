//! What a person wrote, from the first letter until the agent's own record shows it. The texts that were not sent yet
//! are kept on this computer over a restart, each through the secret filter.

mod choices;
mod sent;

use crate::app::{Followup, Pick, QUOTED, Reply, hide, sent_by};
use crate::graph::Agent;
use crate::kept;
use crate::pictures::{cleaned, noted, split};
use crate::task::Picked;
use agentmind_engine::Folders;
use choices::{Chosen, ChosenMode};
use sent::Sent;
pub use sent::{Another, Look, Next, Pending};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

const FILE: &str = "drafts.json";
/// For so many seconds after a message left with another model, the session's record may still say nothing about it.
const SHOWS: i64 = 120;

/// What a chip in a sentence stands for.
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

/// The session that the next task goes on with, by its words in the text. The agent gets more about it than about one that
/// is only named, because it never saw that session.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Handed {
    pub name: String,
    pub id: String,
    /// As in `Named::Session`.
    #[serde(skip)]
    pub about: Option<String>,
}

/// A session that a text names.
#[derive(Clone, PartialEq, Debug)]
pub struct Mentioned {
    /// The words in the sentence.
    pub name: String,
    pub id: String,
    /// What is sent about it, when that is known.
    pub about: Option<String>,
}

/// The text as the agent gets it: what the sessions in it are stands below the sentence. `ask` says it for the agent that
/// gets this text. What is known was said for another one, perhaps on another computer, so it only fills in.
pub fn whole(text: &str, named: &[Mentioned], ask: impl Fn(&str) -> Reply<String>) -> Reply<String> {
    named.iter().try_fold(text.to_string(), |text, Mentioned { name, id, about }| {
        let about = ask(id).or_else(|why| about.clone().ok_or(why))?;
        Ok(text + &below(name, &about))
    })
}

/// How a session that the sentence names is told below it.
fn below(name: &str, about: &str) -> String {
    format!("\n\n{name}\n{about}")
}

/// Texts in one box, with a blank line between them.
fn joined<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    texts.into_iter().filter(|text| !text.trim().is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// The words of a message, to find it again in the agent's own record: without a teammate's name above it, and without
/// its line breaks. The record can cut a long one.
pub fn plain(text: &str) -> Arc<str> {
    let words = sent_by("Follow-up", text).map_or(text, |(_, words)| words);
    hide(split(&noted(words)).1)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(2000)
        .collect::<String>()
        .into()
}

/// A waiting follow-up that is being given new words.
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

    /// The agent took the follow-up before the change was saved: what the box holds now, and what the person has to know.
    /// New words are not lost and not sent either. They stand before the draft that waited, and the person decides.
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
    /// The files and sessions that were chosen, by their words in a sentence. A draft that comes back shows them as before.
    pub named: BTreeMap<String, Named>,
    pub handed: Option<Handed>,
    /// By session.
    chosen: BTreeMap<String, Chosen>,
    modes: BTreeMap<String, ChosenMode>,
    /// What was chosen here, or taken back, and the engine does not know yet, by session.
    #[serde(skip)]
    pub picks: Vec<(String, Pick, bool)>,
    /// By session: the other agent that its next text goes to, and with which model.
    #[serde(skip)]
    pub others: BTreeMap<String, (Agent, Picked)>,
    /// By session. The draft waits meanwhile and comes back.
    #[serde(skip)]
    pub edits: BTreeMap<String, Edit>,
    #[serde(skip)]
    sent: BTreeMap<String, Vec<Sent>>,
    /// The sessions whose texts are being brought to the queue.
    #[serde(skip)]
    brings: BTreeSet<String>,
    /// Why something was not done, by session.
    #[serde(skip)]
    problems: BTreeMap<String, String>,
    #[serde(skip)]
    count: i64,
}

impl Drafts {
    pub fn load() -> Self {
        Folders::find().map(|folders| kept::read(&folders.data.join(FILE))).unwrap_or_default()
    }

    /// Writes what there is at that moment, so of two savings the last one is always the newest.
    pub fn save(drafts: &Mutex<Self>) {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        // The filter is slow for the window, which waits for this lock.
        let now = drafts.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let write =
            || Ok::<_, Box<dyn std::error::Error>>(kept::write(&Folders::find()?.data.join(FILE), &now.kept())?);
        if let Err(e) = write() {
            eprintln!("agentmind: could not save {FILE}: {e}");
        }
    }

    /// What goes to the disk: also a text that left the box, until it is safe in the queue.
    fn kept(&self) -> Self {
        let keys = self.texts.keys().chain(self.sent.keys());
        let text = |key: &String| {
            (key.clone(), cleaned(&joined(self.unsaved(key).map(|s| s.text.as_str()).chain([self.text(key)]))))
        };
        let texts: BTreeMap<_, _> = keys.map(text).filter(|(_, text)| !text.is_empty()).collect();
        let named = self.named.iter().filter(|(name, _)| texts.values().any(|text| text.contains(name.as_str())));
        let handed = self.handed.clone().filter(|handed| texts.values().any(|text| text.contains(&handed.name)));
        // The one without checks holds only while the window that asked about it is there.
        let modes = self
            .modes
            .iter()
            .filter(|(_, chosen)| !chosen.mode.is_unchecked())
            .map(|(id, chosen)| (id.clone(), chosen.clone()))
            .collect();
        Self {
            named: named.map(|(name, what)| (name.clone(), what.clone())).collect(),
            handed,
            texts,
            chosen: self.chosen.clone(),
            modes,
            ..Self::default()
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

    /// Nothing is kept for sessions that the person deleted.
    pub fn drop_all(&mut self, ids: &[String]) {
        for id in ids {
            self.texts.remove(id);
            self.chosen.remove(id);
            self.modes.remove(id);
            self.others.remove(id);
            self.edits.remove(id);
            self.sent.remove(id);
            self.problems.remove(id);
        }
    }

    /// Puts a text back into the box, before what was typed since.
    pub fn give_back(&mut self, key: &str, text: &str) {
        let both = joined([text, self.text(key)]);
        self.write(key, both);
    }

    /// Something for the box of a session that is not on the screen now: for the follow-up that is edited there, or the draft.
    pub fn add_later(&mut self, key: &str, text: &str) {
        match self.edits.get_mut(key) {
            Some(edit) => edit.now = joined([edit.now.as_str(), text]),
            None => self.give_back(key, text),
        }
    }

    pub fn trouble(&mut self, key: &str, why: String) {
        self.problems.insert(key.into(), why);
    }

    pub fn forgive(&mut self, key: &str) {
        self.problems.remove(key);
    }

    pub fn problem(&self, key: &str) -> Option<&String> {
        self.problems.get(key)
    }

    /// A text that was sent, without the quotes below it about its sessions, so that changing it shows the sentence and its
    /// chips. The quotes say which sessions these are, also after a restart.
    pub fn sentence(&mut self, text: &str) -> String {
        let (mut end, mut from) = (text.len(), 0);
        while let Some(at) = text[from..].find(&format!("\n{QUOTED}")).map(|ix| from + ix) {
            let start = text[..at].rfind("\n\n").unwrap_or(at);
            end = end.min(start);
            from = at + 1;
            let id =
                text[from..].lines().find_map(|line| line.trim_start_matches(['>', ' ']).strip_prefix("session: "));
            if let (Some(id), Some(name)) = (id, text.get(start + 2..at)) {
                self.named.entry(name.into()).or_insert_with(|| Named::Session { id: id.trim().into(), about: None });
            }
        }
        text[..end].into()
    }

    /// The change cannot be saved any more, because its follow-up left. The box holds a text again.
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
mod tests;
