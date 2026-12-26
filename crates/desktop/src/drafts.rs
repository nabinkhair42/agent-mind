//! What a person wrote, from the first letter until the agent's own record shows it. The texts that were not sent yet
//! are kept on this computer over a restart, each through the secret filter.

use crate::app::{Choice, Followup, Mode, Model, Modes, QUOTED, Reply, hide, sent_by};
use crate::graph::{Agent, Session, State};
use crate::pictures::{cleaned, noted, split};
use crate::task::Picked;
use crate::{kept, words};
use agentmind_engine::Folders;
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

/// The sessions that a text names: the words in the sentence, the id, and what is sent about it when that is known.
pub type Sessions = Vec<(String, String, Option<String>)>;

/// The text as the agent gets it: what the sessions in it are stands below the sentence. `ask` says it for the agent that
/// gets this text. What is known was said for another one, perhaps on another computer, so it only fills in.
pub fn whole(text: &str, named: &Sessions, ask: impl Fn(&str) -> Reply<String>) -> Reply<String> {
    named.iter().try_fold(text.to_string(), |text, (name, id, about)| {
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
    hide(split(&noted(words)).1).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(2000).collect::<String>().into()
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
            (true, false) => "It went out with the old words before you saved your change. Your new text is still here.",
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
    named: Sessions,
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

/// The model that the person chose for a session. It holds for each text until the session's own record shows it.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct Chosen {
    picked: Picked,
    /// Once a text left with it: what the record said then, and when one still waited.
    left: Option<(Option<String>, Option<String>, i64)>,
}

/// The same for a mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ChosenMode {
    mode: Mode,
    /// Once a text left with it: when one still waited.
    left: Option<i64>,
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
        let write = || Ok::<_, Box<dyn std::error::Error>>(kept::write(&Folders::find()?.data.join(FILE), &now.kept())?);
        if let Err(e) = write() {
            eprintln!("agentmind: could not save {FILE}: {e}");
        }
    }

    /// What goes to the disk: also a text that left the box, until it is safe in the queue.
    fn kept(&self) -> Self {
        let keys = self.texts.keys().chain(self.sent.keys());
        let text = |key: &String| (key.clone(), cleaned(&joined(self.unsaved(key).map(|s| s.text.as_str()).chain([self.text(key)]))));
        let texts: BTreeMap<_, _> = keys.map(text).filter(|(_, text)| !text.is_empty()).collect();
        let named = self.named.iter().filter(|(name, _)| texts.values().any(|text| text.contains(name.as_str())));
        let handed = self.handed.clone().filter(|handed| texts.values().any(|text| text.contains(&handed.name)));
        // The one without checks holds only while the window that asked about it is there.
        let modes = self.modes.iter().filter(|(_, chosen)| !chosen.mode.is_unchecked()).map(|(id, chosen)| (id.clone(), chosen.clone())).collect();
        Self { named: named.map(|(name, what)| (name.clone(), what.clone())).collect(), handed, texts, chosen: self.chosen.clone(), modes, ..Self::default() }
    }

    /// The person chose a model. What the session works with already needs no choice, unless something before it changes that.
    pub fn choose(&mut self, session: &Session, picked: Picked) {
        let same = picked.is_in(session.model.as_deref(), session.effort.as_deref()) && picked.effort == session.effort;
        if same && self.sent.get(&session.id).is_none_or(Vec::is_empty) {
            self.chosen.remove(&session.id);
        } else {
            self.chosen.insert(session.id.clone(), Chosen { picked, left: None });
        }
    }

    /// The model that the next text of a session goes with, while the record does not show it. `list` are those that can be
    /// chosen now, and None is not known yet.
    pub fn chosen(&self, key: &str, list: Option<&Reply<Vec<Model>>>) -> Option<Picked> {
        let chosen = self.chosen.get(key)?;
        // Its first text is on its way, so the others follow it.
        let picked = if chosen.left.is_some() { chosen.picked.clone() } else { chosen.picked.among(list) };
        picked.model.is_some().then_some(picked)
    }

    /// The person chose a mode. `now` is the one that the session is in.
    pub fn choose_mode(&mut self, key: &str, mode: Mode, now: Option<&Mode>) {
        if now == Some(&mode) && self.sent.get(key).is_none_or(Vec::is_empty) {
            self.modes.remove(key);
        } else {
            self.modes.insert(key.into(), ChosenMode { mode, left: None });
        }
    }

    /// The mode that the next text of a session goes with, while the session is not in it. None for the modes is not known yet.
    pub fn mode(&self, key: &str, modes: Option<&Modes>) -> Option<Mode> {
        let chosen = self.modes.get(key)?;
        let can = chosen.left.is_some() || modes.is_none_or(|modes| modes.all.contains(&chosen.mode));
        can.then(|| chosen.mode.clone())
    }

    /// The session says that it is in this mode now.
    pub fn is_in(&mut self, key: &str, now: Option<&Mode>) {
        if self.modes.get(key).is_some_and(|chosen| now == Some(&chosen.mode)) {
            self.modes.remove(key);
        }
    }

    fn settle_mode(&mut self, session: &Session, failed: bool, now: i64) {
        let Some(chosen) = self.modes.get_mut(&session.id) else { return };
        let list = self.sent.get(&session.id).map(Vec::as_slice).unwrap_or_default();
        if list.iter().any(|s| s.choice.mode.as_ref() == Some(&chosen.mode.id)) {
            chosen.left = Some(now);
        } else if let Some(at) = chosen.left.filter(|_| list.is_empty()) {
            if failed {
                chosen.left = None;
            } else if session.state != State::Working && now - at > SHOWS {
                self.modes.remove(&session.id);
            }
        }
    }

    /// Takes a choice away once the record shows it, or something else after all that was sent with it.
    fn settle(&mut self, session: &Session, failed: bool, now: i64) {
        let Some(chosen) = self.chosen.get_mut(&session.id) else { return };
        let list = self.sent.get(&session.id).map(Vec::as_slice).unwrap_or_default();
        let record = (session.model.clone(), session.effort.clone());
        if list.iter().any(|s| s.choice == chosen.picked.choice()) {
            let (model, effort) = chosen.left.take().map_or(record, |(model, effort, _)| (model, effort));
            chosen.left = Some((model, effort, now));
            return;
        }
        let Some((model, effort, at)) = &chosen.left else { return };
        let shows = chosen.picked.is_in(session.model.as_deref(), session.effort.as_deref());
        let other = (model, effort) != (&record.0, &record.1);
        if !list.is_empty() {
        } else if failed && !shows {
            chosen.left = None;
        } else if shows || other || session.state != State::Working && now - at > SHOWS {
            self.chosen.remove(&session.id);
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
            let id = text[from..].lines().find_map(|line| line.trim_start_matches(['>', ' ']).strip_prefix("session: "));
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
    pub fn leave(&mut self, key: &str, text: String, named: Sessions, now: bool, choice: Choice, at: i64) -> bool {
        let first = self.unsaved(key).next().is_none();
        self.texts.remove(key);
        self.problems.remove(key);
        self.count += 1;
        let shown = cleaned(&whole(&text, &named, |_| Err(String::new())).unwrap_or_else(|_| text.clone()));
        let sent = Sent { nr: self.count, id: None, plain: plain(&shown), shown, text, named, now, choice, at, after: None, near: now, seen: false, gone: None };
        self.sent.entry(key.into()).or_default().push(sent);
        first
    }

    /// The next text for the queue: its words, the sessions it names, whether it goes into the running turn, and its model.
    pub fn next(&self, key: &str) -> Option<(String, Sessions, bool, Choice)> {
        self.unsaved(key).next().map(|s| (s.text.clone(), s.named.clone(), s.now, s.choice.clone()))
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
            list.push(Sent { nr: self.count, id: Some(q.id), text: q.text.clone(), named: Vec::new(), shown: q.text.clone(), plain: words, now: false, choice: Choice::default(), at, after: None, near: false, seen: false, gone: None });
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
        let mut said: Vec<Pending> = list.iter().filter(|s| s.gone.is_some()).map(|s| pending(s, String::new())).collect();
        let (free, mut waits, mut tray) = (free(session), false, Vec::new());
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
                tray.push(Followup { id: -sent.nr, text, from: None, failed: None, unsure: false, sending: true, given: None, hidden: false, editable: false, to: None, at: None, until: None });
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
    let open = matches!(session.state, State::Ready | State::Open) || (session.state == State::Finished && session.goes_on && !session.needs_app);
    open && session.agents_working == 0 && session.blocked.is_none() && session.needs_you.is_none() && session.paused.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Given;
    use crate::kept::tests::session;

    #[test]
    fn a_draft_keeps_its_pictures_over_a_restart_and_the_conversation_finds_it_by_its_words() {
        let copy = [format!("/home/me/.agentmind/pictures/agentmind-{}.png", "0".repeat(32))];
        let text = crate::pictures::with("Why?", &copy);
        let mut drafts = Drafts::default();
        drafts.write("a", text.clone());
        drafts.edits.insert("b".into(), Edit { followup: 1, whole: "Look".into(), was: "Look".into(), now: "Look here".into() });
        drafts.add_later("b", &crate::pictures::with("", &copy));
        assert_eq!((drafts.edits["b"].now.clone(), drafts.text("b")), (crate::pictures::with("Look here", &copy), ""));
        assert_eq!(drafts.kept().text("a"), text);
        assert_eq!([&*plain(&text), &*plain("[Picture]\nWhy?"), &*plain(&crate::pictures::with("", &copy))], ["Why?", "Why?", ""]);
        // A session that the sentence names is told below the pictures, and changing the follow-up shows both again.
        let below = format!("{text}\n\n@Cart\n{QUOTED}\n> session: b");
        assert_eq!(drafts.sentence(&below), text);
    }

    fn row(id: i64, text: &str) -> Followup {
        Followup { id, text: text.into(), from: None, failed: None, unsure: false, sending: false, given: None, hidden: false, editable: true, to: None, at: Some(0), until: None }
    }

    fn asked(all: &[(i64, &str)]) -> Vec<(i64, Arc<str>)> {
        all.iter().map(|(key, text)| (*key, plain(text))).collect()
    }

    /// The texts on the tray and those in the conversation.
    fn at(drafts: &mut Drafts, state: State, queue: &[Followup], said: &[(i64, &str)], now: i64) -> (Vec<String>, Vec<String>) {
        let (session, asked) = (session("s", 0, state), asked(said));
        let (tray, pending) = drafts.look(&Look { session: &session, queue, known: drafts.newest("s"), asked: Some(&asked), today: "", now });
        (tray.into_iter().map(|f| f.text).collect(), pending.into_iter().map(|p| p.text).collect())
    }

    fn texts(tray: &[&str], said: &[&str]) -> (Vec<String>, Vec<String>) {
        let own = |all: &[&str]| all.iter().map(|text| text.to_string()).collect();
        (own(tray), own(said))
    }

    #[test]
    fn a_chosen_model_holds_until_the_record_shows_it() {
        let model = |id: &str| Model { id: id.into(), name: id.to_uppercase(), efforts: vec!["low".into(), "high".into()], effort: None };
        let picked = |id: &str| Picked { model: Some(model(id)), effort: Some("high".into()) };
        let with = |id: &str, state| Session { model: Some(id.to_uppercase()), effort: Some("high".into()), ..session("s", 0, state) };
        let look = |drafts: &mut Drafts, session: &Session, queue: &[Followup], now| {
            drafts.look(&Look { session, queue, known: drafts.newest("s"), asked: Some(&asked(&[(4, "go on")])), today: "", now });
            drafts.chosen("s", Some(&Ok(vec![]))).map(|picked| picked.model.unwrap().id)
        };
        let old = with("old", State::Ready);
        let mut drafts = Drafts::default();
        drafts.choose(&old, picked("old"));
        assert_eq!(drafts.chosen("s", None), None, "it works with that already");
        drafts.choose(&old, picked("new"));
        assert_eq!(serde_json::from_value::<Drafts>(serde_json::to_value(drafts.kept()).unwrap()).unwrap().chosen("s", None), Some(picked("new")), "a restart");
        assert_eq!((drafts.chosen("s", Some(&Ok(vec![model("new")]))), drafts.chosen("s", Some(&Err("no".into())))), (Some(picked("new")), None));
        assert_eq!(look(&mut drafts, &old, &[], 0), None, "nothing goes with one that cannot be chosen any more");

        // Once a text left with it, the next ones follow, whatever can be chosen then.
        drafts.leave("s", "next".into(), Vec::new(), false, picked("new").choice(), 0);
        assert_eq!(drafts.next("s").unwrap().3, picked("new").choice());
        drafts.queued("s", 7, "next");
        assert_eq!(look(&mut drafts, &old, &[row(7, "next")], 300).as_deref(), Some("new"));
        drafts.choose(&old, picked("old"));
        assert_eq!(drafts.chosen("s", None), Some(picked("old")), "what waits changes the session before the next one");
        drafts.choose(&old, picked("new"));
        look(&mut drafts, &old, &[row(7, "next")], 300);
        assert_eq!(look(&mut drafts, &old, &[], 301).as_deref(), Some("new"), "the record has no answer yet");
        let mut answered = drafts.clone();
        assert_eq!(look(&mut answered, &with("new", State::Working), &[], 312), None);
        assert_eq!(look(&mut drafts, &old, &[], 500), None, "its agent did not say which it was");

        // An older one that failed does not keep the choice.
        let older = Followup { failed: Some("no".into()), ..row(1, "older") };
        drafts.choose(&old, picked("new"));
        drafts.leave("s", "next".into(), Vec::new(), false, picked("new").choice(), 0);
        drafts.queued("s", 9, "next");
        look(&mut drafts, &old, &[older.clone(), row(9, "next")], 1);
        look(&mut drafts, &old, std::slice::from_ref(&older), 300);
        look(&mut drafts, &with("new", State::Working), &[older], 312);
        assert_eq!(drafts.chosen("s", None), None);

        // It failed, so the choice waits for another text.
        drafts.choose(&old, picked("new"));
        drafts.leave("s", "one".into(), Vec::new(), false, picked("new").choice(), 0);
        drafts.queued("s", 8, "one");
        look(&mut drafts, &old, &[row(8, "one")], 1);
        look(&mut drafts, &old, &[Followup { failed: Some("no".into()), ..row(8, "one") }], 2);
        assert_eq!(drafts.chosen("s", Some(&Ok(vec![model("new")]))), Some(picked("new")));
        assert_eq!(drafts.chosen("s", Some(&Err("no".into()))), None);
    }

    #[test]
    fn a_chosen_mode_holds_until_the_session_is_in_it() {
        let mode = |id: &str| Mode { id: id.into(), ..Mode::default() };
        let (ask, plan, free) = (mode("default"), mode("plan"), session("s", 0, State::Ready));
        let can = |all: &[&Mode]| Modes { now: Some(ask.clone()), all: all.iter().map(|mode| (*mode).clone()).collect(), ..Modes::default() };
        let look = |drafts: &mut Drafts, queue: &[Followup], now| {
            drafts.look(&Look { session: &free, queue, known: drafts.newest("s"), asked: Some(&asked(&[(4, "go on")])), today: "", now });
            drafts.mode("s", Some(&can(&[]))).map(|mode| mode.id)
        };
        let mut drafts = Drafts::default();
        drafts.choose_mode("s", ask.clone(), Some(&ask));
        assert_eq!(drafts.mode("s", None), None, "it is in that already");
        drafts.choose_mode("s", plan.clone(), Some(&ask));
        assert_eq!((drafts.mode("s", Some(&can(&[&plan]))), look(&mut drafts, &[], 0)), (Some(plan.clone()), None), "only while it can be chosen");
        let choice = Choice { mode: Some("plan".into()), ..Choice::default() };
        let leaves = |drafts: &mut Drafts| {
            drafts.leave("s", "next".into(), Vec::new(), false, choice.clone(), 0);
            drafts.queued("s", 7, "next");
            look(drafts, &[row(7, "next")], 1)
        };
        // Then the session has begun with it, and can be too busy to take another.
        assert_eq!(leaves(&mut drafts).as_deref(), Some("plan"));
        assert_eq!(look(&mut drafts, &[], 2).as_deref(), Some("plan"));
        let mut late = drafts.clone();
        drafts.is_in("s", Some(&ask));
        assert_eq!(look(&mut drafts, &[], 3).as_deref(), Some("plan"));
        drafts.is_in("s", Some(&plan));
        assert_eq!(look(&mut drafts, &[], 3), None);
        assert_eq!(look(&mut late, &[], 500), None, "nothing says which it is in");
        // It failed, so the choice waits for another text.
        drafts.choose_mode("s", plan.clone(), None);
        leaves(&mut drafts);
        look(&mut drafts, &[Followup { failed: Some("no".into()), ..row(7, "next") }], 2);
        assert_eq!((drafts.mode("s", Some(&can(&[&plan]))), drafts.mode("s", Some(&can(&[])))), (Some(plan.clone()), None));
        // After a restart the person is asked again before nothing is checked.
        assert_eq!(drafts.kept().mode("s", None), Some(plan));
        drafts.choose_mode("s", mode("bypassPermissions"), None);
        assert!(drafts.mode("s", None).is_some() && drafts.kept().mode("s", None).is_none());
    }

    #[test]
    fn a_refused_text_comes_back_before_what_was_typed_since() {
        let mut drafts = Drafts::default();
        drafts.write("s", "one".into());
        assert!(drafts.leave("s", "one".into(), Vec::new(), false, Choice::default(), 0));
        assert!(!drafts.leave("s", "two".into(), Vec::new(), false, Choice::default(), 0), "it goes behind the first");
        assert_eq!(drafts.text("s"), "", "Enter empties the box at once");
        drafts.write("s", "three".into());
        drafts.write("other", "mine".into());
        drafts.came_back("s", "No.".into());
        assert_eq!((drafts.text("s"), drafts.problem("s").unwrap().as_str(), drafts.next("s").is_none()), ("one\n\ntwo\n\nthree", "No.", true));
        assert_eq!((drafts.text("other"), drafts.problem("other")), ("mine", None), "another session has nothing to do with it");
    }

    #[test]
    fn a_message_to_a_free_session_stands_in_the_conversation_until_the_record_has_it() {
        let mut drafts = Drafts::default();
        let ready = |drafts: &mut Drafts, queue: &[Followup], said: &[(i64, &str)], now| at(drafts, State::Ready, queue, said, now);
        drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 0);
        let old = [(5, "go on"), (3, "hello")];
        let old: Vec<_> = old.into_iter().rev().collect();
        assert_eq!(ready(&mut drafts, &[], &old, 0), texts(&[], &["go on"]), "an older message has the same words");
        // It is in the queue already, but its id is not known yet.
        assert_eq!(ready(&mut drafts, &[row(7, "go on")], &old, 0), texts(&[], &["go on"]));
        drafts.queued("s", 7, "go on");
        assert_eq!(ready(&mut drafts, &[row(7, "go on")], &old, 1), texts(&[], &["go on"]));
        let given = Followup { sending: true, given: Some(Given::NotStarted), ..row(7, "go on") };
        assert_eq!(at(&mut drafts, State::Working, std::slice::from_ref(&given), &old, 60), texts(&[], &["go on"]));
        let new = [&old[..], &[(9, "go on")]].concat();
        assert_eq!(at(&mut drafts, State::Working, &[given], &new, 61), texts(&[], &[]), "never twice");
        assert_eq!((at(&mut drafts, State::Working, &[], &new, 62), drafts.newest("s")), (texts(&[], &[]), 0));
        // A second one with the same words is not the first one.
        drafts.leave("s", "go on".into(), Vec::new(), false, Choice::default(), 63);
        assert_eq!(ready(&mut drafts, &[], &new, 63), texts(&[], &["go on"]));
    }

    #[test]
    fn it_waits_on_the_tray_while_the_agent_is_busy_or_nobody_takes_it() {
        let mut drafts = Drafts::default();
        drafts.leave("s", "one".into(), Vec::new(), false, Choice::default(), 0);
        assert_eq!(at(&mut drafts, State::Working, &[], &[], 0), texts(&["one"], &[]));
        drafts.queued("s", 1, "one");
        assert_eq!(at(&mut drafts, State::Working, &[row(1, "one")], &[], 1), texts(&["one"], &[]));
        // The queue on the screen is older than the next one.
        drafts.leave("s", "two".into(), Vec::new(), false, Choice::default(), 1);
        assert_eq!(at(&mut drafts, State::Ready, &[row(1, "one")], &[], 2), texts(&["two"], &["one"]), "only the first goes out");
        assert_eq!(at(&mut drafts, State::Ready, &[row(1, "one")], &[], 30), texts(&["one", "two"], &[]), "nobody took it");
        drafts.queued("s", 2, "two");
        // It left the queue, and the record does not show it yet.
        assert_eq!(at(&mut drafts, State::Working, &[row(2, "two")], &[], 31), texts(&["two"], &["one"]));
        assert_eq!(at(&mut drafts, State::Working, &[row(2, "two")], &[(4, "/one")], 32), texts(&["two"], &[]), "also with other words");
        drafts.forget("s", 2);
        assert_eq!(at(&mut drafts, State::Working, &[], &[(4, "/one")], 33), texts(&[], &[]), "a removed one did not go out");
        // What failed stands on the tray.
        let failed = Followup { failed: Some("no".into()), ..row(3, "three") };
        assert_eq!(at(&mut drafts, State::Ready, &[failed], &[], 34), texts(&["three"], &[]));
    }

    #[test]
    fn one_for_now_goes_to_the_conversation_and_an_edited_one_stays_on_the_tray() {
        let mut drafts = Drafts::default();
        drafts.leave("s", "now".into(), Vec::new(), true, Choice::default(), 0);
        assert_eq!((drafts.next("s").unwrap().2, at(&mut drafts, State::Working, &[], &[], 0)), (true, texts(&[], &["now"])));
        drafts.edits.insert("e".into(), Edit { followup: 4, whole: "old".into(), was: "old".into(), now: "new".into() });
        assert!(!drafts.overtaken("e", &[row(4, "old")]));
        assert!(drafts.overtaken("e", &[]) && drafts.edits.is_empty());
        assert_eq!(drafts.text("e"), "new");
        assert!(drafts.problem("e").unwrap().contains("went out with the old words"));
    }

    #[test]
    fn a_change_that_comes_too_late_stays_in_the_box() {
        let edit = |now: &str| Edit { followup: 1, whole: "old".into(), was: "old".into(), now: now.into() };
        assert_eq!(edit("new").overtaken(false, "a draft").0, "new\n\na draft");
        assert_eq!(edit("new").overtaken(true, " ").0, "new");
        // Nothing was changed, so the old words do not come back and cannot go out twice.
        assert_eq!([edit("old ").overtaken(false, "a draft").0, edit("").overtaken(false, "").0], ["a draft", ""]);
    }

    #[test]
    fn a_restart_keeps_the_texts_and_their_chips_but_no_secret() {
        let folder = std::env::temp_dir().join(format!("agentmind-drafts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut drafts = Drafts::default();
        drafts.named.insert("@src/cart.rs".into(), Named::File("src/cart.rs".into()));
        drafts.named.insert("@Fix".into(), Named::Session { id: "x".into(), about: Some("made up".into()) });
        drafts.leave("s", "in @src/cart.rs".into(), Vec::new(), false, Choice::default(), 0);
        let handed = |name: &str| Some(Handed { name: name.into(), id: "session:x".into(), about: None });
        drafts.handed = handed("@Fix");
        assert_eq!(drafts.kept().handed, None, "no text names it any more");
        drafts.handed = handed("@src/cart.rs");
        drafts.write("s", "password=zebrafish1".into());
        kept::write(&folder.join(FILE), &drafts.kept()).unwrap();
        let back: Drafts = kept::read(&folder.join(FILE));
        std::fs::remove_dir_all(folder).unwrap();
        assert!(back.text("s").starts_with("in @src/cart.rs\n\n") && !back.text("s").contains("zebrafish1"));
        assert_eq!(back.named.keys().collect::<Vec<_>>(), ["@src/cart.rs"], "only what a text names");
        assert!(back.next("s").is_none() && back.handed == handed("@src/cart.rs"));
    }

    #[test]
    fn the_agent_reads_below_the_sentence_what_a_session_is() {
        let named: Sessions = vec![("@Fix".into(), "session:x".into(), None), ("@\"a b\"".into(), "session:y".into(), None)];
        let about = |id: &str| Ok(format!("{QUOTED} More:\n> session: {id}\n> title: a\n\nb"));
        let whole = whole("As in @Fix\n\nand @\"a b\"", &named, about).unwrap();
        assert!(whole.starts_with("As in @Fix\n\nand @\"a b\"\n\n@Fix\nAnother agent session"));
        // Nothing is known about them, as after a restart.
        let mut drafts = Drafts::default();
        assert_eq!(drafts.sentence(&whole), "As in @Fix\n\nand @\"a b\"");
        assert_eq!(drafts.named["@\"a b\""], Named::Session { id: "session:y".into(), about: None });
        assert_eq!(drafts.sentence("no session"), "no session");
    }
}
