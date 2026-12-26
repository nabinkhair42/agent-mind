//! What a person wrote, from the first letter until the agent's own record shows it. The texts that were not sent yet
//! are kept on this computer over a restart, each through the secret filter.

mod choices;

use crate::app::{Choice, Followup, QUOTED, Reply, hide, sent_by};
use crate::graph::{Agent, Session, State};
use crate::pictures::{cleaned, noted, split};
use crate::task::Picked;
use crate::{kept, words};
use agentmind_engine::Folders;
use choices::{Chosen, ChosenMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

const FILE: &str = "drafts.json";
/// For so many seconds a text stands in the conversation although nobody has taken it. Then it waits on the tray.
const SOON: i64 = 10;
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

/// A text that left the box.
#[derive(Clone)]
struct Sent {
    nr: i64,
    /// None until it is in the queue.
    id: Option<i64>,
    text: String,
    named: Vec<Mentioned>,
    /// All of it as it may be shown, and its `plain` words.
    shown: String,
    plain: Arc<str>,
    /// It goes into the running turn.
    now: bool,
    /// The model that was in the box.
    choice: Choice,
    at: i64,
    /// The person's last message in the conversation before this one. `i64::MIN` before the first.
    after: Option<i64>,
    /// It stood in the conversation already, and does not go back to the tray for a moment.
    near: bool,
    /// The agent's own record shows it.
    seen: bool,
    /// Since when the queue no longer has it.
    gone: Option<i64>,
}

/// The next text for the queue.
pub struct Next {
    pub text: String,
    pub named: Vec<Mentioned>,
    /// It goes into the running turn.
    pub now: bool,
    pub choice: Choice,
}

/// What `Drafts::look` goes by.
pub struct Look<'a> {
    pub session: &'a Session,
    pub queue: &'a [Followup],
    /// What `newest` said before the queue was read: a later one is not in it yet.
    pub known: i64,
    /// The person's messages in the conversation. None while its end is not loaded.
    pub asked: Option<&'a [(i64, Arc<str>)]>,
    pub today: &'a str,
    pub now: i64,
}

/// A message that stands in the conversation before the agent's own record has it.
#[derive(Clone, PartialEq, Debug)]
pub struct Pending {
    /// Below zero, so that it is no message of the record.
    pub key: i64,
    pub text: String,
    /// Its state. Empty when the agent has it.
    pub says: String,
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
    /// By session: the other agent that its next text goes to, and with which model.
    #[serde(skip)]
    pub others: BTreeMap<String, (Agent, Picked)>,
    /// By session. The draft waits meanwhile and comes back.
    #[serde(skip)]
    pub edits: BTreeMap<String, Edit>,
    #[serde(skip)]
    sent: BTreeMap<String, Vec<Sent>>,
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

    /// What waits in the box of one session goes into that of another.
    pub fn move_text(&mut self, from: &str, to: &str) {
        if let Some(text) = self.texts.remove(from) {
            self.give_back(to, &text);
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

    fn unsaved(&self, key: &str) -> impl Iterator<Item = &Sent> {
        self.sent.get(key).into_iter().flatten().filter(|s| s.id.is_none())
    }

    /// The text leaves the box, with the model that stood there. True when nobody brings the texts of this session to the
    /// queue yet.
    pub fn leave(
        &mut self,
        key: &str,
        text: String,
        named: Vec<Mentioned>,
        now: bool,
        choice: Choice,
        at: i64,
    ) -> bool {
        let first = self.unsaved(key).next().is_none();
        self.texts.remove(key);
        self.problems.remove(key);
        self.count += 1;
        let shown = cleaned(&whole(&text, &named, |_| Err(String::new())).unwrap_or_else(|_| text.clone()));
        let sent = Sent {
            nr: self.count,
            id: None,
            plain: plain(&shown),
            shown,
            text,
            named,
            now,
            choice,
            at,
            after: None,
            near: now,
            seen: false,
            gone: None,
        };
        self.sent.entry(key.into()).or_default().push(sent);
        first
    }

    pub fn next(&self, key: &str) -> Option<Next> {
        self.unsaved(key).next().map(|s| Next {
            text: s.text.clone(),
            named: s.named.clone(),
            now: s.now,
            choice: s.choice.clone(),
        })
    }

    /// The text that was `next` is in the queue, with all that the agent gets.
    pub fn queued(&mut self, key: &str, id: i64, whole: &str) {
        let Some(list) = self.sent.get_mut(key) else { return };
        // The queue can have been looked at in between.
        list.retain(|s| s.id != Some(id));
        if let Some(sent) = list.iter_mut().find(|s| s.id.is_none()) {
            (sent.id, sent.shown) = (Some(id), cleaned(whole));
            sent.plain = plain(&sent.shown);
        }
    }

    /// `next` was refused, so it and those behind it come back into the box.
    pub fn came_back(&mut self, key: &str, why: String) {
        let texts = joined(self.unsaved(key).map(|s| s.text.as_str()));
        if let Some(list) = self.sent.get_mut(key) {
            list.retain(|s| s.id.is_some());
        }
        self.stays(key);
        self.give_back(key, &texts);
        self.trouble(key, why);
    }

    /// Nothing went out with the choice, so it waits for another text.
    fn stays(&mut self, key: &str) {
        if let Some(chosen) = self.chosen.get_mut(key) {
            chosen.left = None;
        }
        if let Some(chosen) = self.modes.get_mut(key) {
            chosen.left = None;
        }
    }

    /// The person removed a follow-up, so it did not go out.
    pub fn forget(&mut self, key: &str, id: i64) {
        self.stays(key);
        if let Some(list) = self.sent.get_mut(key) {
            list.retain(|s| s.id != Some(id));
        }
    }

    /// The latest follow-up that is followed here. Zero when there is none.
    pub fn newest(&self, key: &str) -> i64 {
        self.sent.get(key).into_iter().flatten().filter_map(|s| s.id).max().unwrap_or(0)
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

    /// Where each follow-up of a session stands: on the tray while it waits for something or needs the person, and in the
    /// conversation from the moment on that the agent takes it. Never in both, and never nowhere.
    pub fn look(&mut self, look: &Look) -> (Vec<Followup>, Vec<Pending>) {
        let Look { session, queue, now, .. } = *look;
        let edited = self.edits.get(&session.id).map(|edit| edit.followup);
        let row = |id: Option<i64>| queue.iter().find(|q| Some(q.id) == id);
        let list = self.sent.entry(session.id.clone()).or_default();
        for q in queue.iter().filter(|q| q.from.is_none() && q.failed.is_none()) {
            if let Some(sent) = list.iter_mut().find(|s| s.id == Some(q.id)) {
                if sent.shown != q.text {
                    (sent.shown, sent.plain) = (q.text.clone(), plain(&q.text));
                }
                continue;
            }
            let words = plain(&q.text);
            if list.iter().any(|s| s.id.is_none() && s.plain == words) {
                continue;
            }
            self.count += 1;
            let at = q.at.unwrap_or(0);
            list.push(Sent {
                nr: self.count,
                id: Some(q.id),
                text: q.text.clone(),
                named: Vec::new(),
                shown: q.text.clone(),
                plain: words,
                now: false,
                choice: Choice::default(),
                at,
                after: None,
                near: false,
                seen: false,
                gone: None,
            });
        }
        // What failed needs the person, and stands on the tray.
        list.retain(|s| row(s.id).is_none_or(|q| q.failed.is_none()));

        let mut floor = 0;
        for sent in list.iter_mut() {
            let queued = row(sent.id);
            let left = queued.is_none() && sent.id.is_some_and(|id| id <= look.known);
            sent.gone = left.then(|| sent.gone.unwrap_or(now));
            let Some(asked) = look.asked else { continue };
            // Taken before anybody looked, it can already be the last message.
            let taken = left || queued.is_some_and(|q| q.sending);
            let before = |back: usize| asked.len().checked_sub(back).map_or(i64::MIN, |ix| asked[ix].0);
            let after = *sent.after.get_or_insert_with(|| before(1 + usize::from(taken)));
            let mut from = asked.iter().position(|(key, _)| *key == after).map_or(0, |ix| ix + 1);
            // Each message of the record is only one of them, and they come in their order.
            if floor > from {
                (from, sent.after) = (floor, Some(asked[floor - 1].0));
            }
            if taken && !sent.seen {
                let same = (from..asked.len()).find(|ix| asked[*ix].1 == sent.plain);
                // The agent can have changed the words, as with a command.
                if let Some(ix) = same.or_else(|| (left && from < asked.len()).then_some(from)) {
                    (sent.seen, floor) = (true, ix + 1);
                }
            }
        }
        list.retain(|s| s.gone.is_none_or(|at| !s.seen && now - at < SOON));

        let sending = format!("Sending to {}", words::speaker(session.agent));
        let pending = |s: &Sent, says: String| Pending { key: -s.nr, text: s.shown.clone(), says };
        let mut said: Vec<Pending> =
            list.iter().filter(|s| s.gone.is_some()).map(|s| pending(s, String::new())).collect();
        let free = free(session);
        let mut waits = false;
        let mut tray = Vec::new();
        for q in queue {
            let Some(sent) = list.iter_mut().find(|s| s.id == Some(q.id)) else {
                // The rest is a text that was just saved, which stands below as a new one.
                if q.from.is_some() || q.failed.is_some() {
                    waits |= q.failed.is_none();
                    tray.push(q.clone());
                }
                continue;
            };
            let taken = q.given.is_some() || (q.sending && session.state != State::Elsewhere);
            if sent.seen && taken {
                continue;
            }
            sent.near = edited != Some(q.id) && (taken || (now - sent.at < SOON && (sent.near || (free && !waits))));
            waits |= !taken;
            if sent.near {
                said.push(pending(sent, if taken { words::waits(q, session, look.today) } else { sending.clone() }));
            } else {
                tray.push(q.clone());
            }
        }
        for sent in list.iter_mut().filter(|s| s.gone.is_none() && row(s.id).is_none()) {
            sent.near |= free && !waits;
            waits = true;
            if sent.near {
                said.push(pending(sent, sending.clone()));
            } else {
                let text = sent.shown.clone();
                tray.push(Followup {
                    id: -sent.nr,
                    text,
                    from: None,
                    failed: None,
                    unsure: false,
                    sending: true,
                    given: None,
                    hidden: false,
                    editable: false,
                    to: None,
                    at: None,
                    until: None,
                });
            }
        }
        let failed = queue.iter().any(|q| q.from.is_none() && q.failed.is_some());
        self.settle(session, failed, now);
        self.settle_mode(session, failed, now);
        (tray, said)
    }
}

/// Whether a follow-up goes to the agent at once.
fn free(session: &Session) -> bool {
    let open = matches!(session.state, State::Ready | State::Open)
        || (session.state == State::Finished && session.goes_on && !session.needs_app);
    open && session.agents_working == 0
        && session.blocked.is_none()
        && session.needs_you.is_none()
        && session.paused.is_none()
}

#[cfg(test)]
mod tests;
