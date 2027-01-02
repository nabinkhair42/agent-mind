use super::{Drafts, Mentioned, SHOWS, joined, plain, whole};
use crate::app::{Choice, Followup, Mode};
use crate::graph::{Agent, Session, State};
use crate::pictures::cleaned;
use crate::task::Picked;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::sync::Arc;

/// In seconds. So long a text comes into the conversation before anybody has taken it, and stays there although the agent
/// is not free. While the agent is free it stays for `SHOWS`, because a start can take a minute and more. Then it waits
/// on the tray, where the person can change it, remove it or send it now.
const SOON: i64 = 10;

/// In seconds, how long the first words of a session that started are waited for, on New task too. Another computer
/// sends them a little later. Until then a message says nothing about its way.
pub const PATIENCE: i64 = 30;

pub const LONGER: &str = "This takes longer than usual";

/// A message of the person in the record: its key, its plain words, and the row of the queue that it became once the
/// engine found that (issue 110).
pub type Asked = (i64, Arc<str>, Option<i64>);

#[derive(Clone, Default, Debug)]
pub(super) struct Sent {
    nr: i64,
    /// Given at Enter, and the row of the queue keeps it, so that the window finds it there by this and never by its
    /// words. Empty for one that the window found in the queue.
    pub(super) key: String,
    /// None until it is in the queue.
    id: Option<i64>,
    pub(super) text: String,
    named: Vec<Mentioned>,
    /// As it may be shown.
    shown: String,
    /// It left the box of this window.
    pub(super) here: bool,
    plain: Arc<str>,
    now: bool,
    pub(super) choice: Choice,
    pub(super) at: i64,
    /// The person's last message in the conversation before this one. `i64::MIN` before the first.
    after: Option<i64>,
    /// It stood in the conversation already, so it does not go back to the tray for a moment.
    near: bool,
    /// The agent rested when it went out, so the next turn is about it, or it goes into the turn that runs.
    begins: bool,
    /// The record has it, as the message with this key. With how many reads of the queue had begun by then.
    pub(super) seen: Option<(u64, i64)>,
    /// Its place in the conversation, from the moment on that it stands there. The queue can have another order.
    place: Option<usize>,
    /// An agent took it, so its mode is that of the session from then on.
    turned: bool,
    /// It left the box before the end of the conversation was loaded, so that can have it already.
    blind: bool,
    /// Since when the queue no longer has it.
    gone: Option<i64>,
    /// It begins the session of somebody else, who goes on with the work. So it is for no queue.
    pub(super) start: Option<(Another, Start)>,
    /// The agent session that wrote it, as `Followup::by` has it. None for the person's own words (issue 118).
    by: Option<String>,
}

/// Who goes on with the work of a session: another agent, or the same one with another account.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Another {
    pub agent: Agent,
    pub picked: Picked,
    /// The id that `Login` has: None is the usual one.
    pub account: Option<String>,
    /// None leaves it to the agent.
    pub mode: Option<Mode>,
}

impl Another {
    /// Whether the session has this agent and account already.
    pub fn is_of(&self, session: &Session) -> bool {
        let account = session.account.as_ref().and_then(|login| login.id.as_ref());
        session.agent == Some(self.agent) && account == self.account.as_ref()
    }

    pub fn choice(&self) -> Choice {
        Choice { mode: self.mode.as_ref().map(|mode| mode.id.clone()), ..self.picked.choice() }
    }
}

/// From Enter on, until the session itself says that it works.
#[derive(Clone, Default, Debug)]
pub(super) struct Turn {
    /// The agent has the message, since this look at the sessions.
    went: bool,
    since: Option<i64>,
    ran: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Start {
    Asked,
    /// The agent has the text, so it must not go out again.
    Runs,
    Failed(String),
}

impl Sent {
    fn unqueued(&self) -> bool {
        self.id.is_none() && self.start.is_none()
    }

    /// What is written after it is for the session that it begins.
    fn starts(&self) -> bool {
        self.id.is_none() && matches!(self.start, Some((_, Start::Asked | Start::Runs)))
    }

    fn is_command(&self) -> bool {
        self.text.trim_start().starts_with('/')
    }

    fn failed(&self) -> bool {
        matches!(self.start, Some((_, Start::Failed(_))))
    }
}

pub struct Next {
    pub text: String,
    pub named: Vec<Mentioned>,
    pub now: bool,
    pub choice: Choice,
}

/// What the window knew when it began to read the queue.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Known {
    /// A later one is not in it yet. Zero when there is none.
    pub newest: i64,
    pub(super) nr: u64,
}

pub struct Look<'a> {
    pub session: &'a Session,
    pub queue: &'a [Followup],
    /// Those that left the queue because their agent has them. Any other one that is not in it was removed.
    pub sent: &'a [i64],
    pub known: Known,
    /// The person's messages in the conversation. None while its end is not loaded.
    pub asked: Option<&'a [Asked]>,
    pub today: &'a str,
    pub now: i64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Pending {
    /// Below zero, so that it is no message of the record.
    pub key: i64,
    pub text: String,
    /// Empty while nothing keeps it.
    pub says: String,
    /// The agent has it.
    pub taken: bool,
    pub begins: bool,
    pub at: i64,
    /// The agent that goes on with the conversation from this message on.
    pub goes_on: Option<Agent>,
    /// The agent session that wrote it, as `Followup::by` has it: then it is no bubble of the person but the quiet line
    /// that the record will have, from the first moment (issue 118).
    pub by: Option<String>,
    /// Set once such a message really waits, or failed: then the line offers what the tray would have. None while it is
    /// on its way, which is over within `SOON` for almost all of them.
    pub waits: Option<Waiting>,
    /// `2026-01-31 14:05` in local time, as the record has it. Empty while that is not known.
    pub local: String,
}

/// What the person can do about a message of another agent session that they have to get out of the way. Its words and
/// its buttons are those that its row on the tray had, because the person must never lose the way out (issue 118).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Waiting {
    /// Its row in the queue.
    pub id: i64,
    /// Why it waits, or why it did not go. `Composer::arrange` fills it in the words of the tray.
    pub says: String,
    pub failed: bool,
    /// Nobody is handing it over, so it can still be taken away. There is no "Send now" beside it: such words go into
    /// the turn that runs by themselves, and `messaging::send_now` takes only what the person wrote.
    pub removable: bool,
}

impl Pending {
    /// Whether it can still change by itself, so the page looks again in a second. One that another agent sent and that
    /// already says why it waits changes only when the queue does, and then the page hears it (issue 118).
    pub fn stirs(&self) -> bool {
        self.by.is_none() || self.waits.is_none()
    }

    /// `since` is when the turn began. The agent often starts on a message before it says that it has it.
    pub fn is_of(&self, since: Option<i64>) -> bool {
        self.taken || self.begins || since.is_some_and(|since| since >= self.at)
    }
}

impl Drafts {
    pub(super) fn unsaved(&self, key: &str) -> impl Iterator<Item = &Sent> {
        let list = self.sent.get(key).into_iter().flatten();
        list.filter(|s| s.id.is_none() && !matches!(s.start, Some((_, Start::Runs))))
    }

    pub fn leave(&mut self, key: &str, text: String, named: Vec<Mentioned>, now: bool, choice: Choice, at: i64) {
        self.texts.remove(key);
        self.forgive(key);
        self.push(key, text, named, now, choice, at);
    }

    /// The text begins the session of somebody else. Returns the id for `runs` and `did_not_start`.
    pub fn leave_to(&mut self, key: &str, another: Another, text: String, named: Vec<Mentioned>, at: i64) -> i64 {
        self.forgive(key);
        let sent = self.push(key, text, named, false, Choice::default(), at);
        sent.start = Some((another, Start::Asked));
        let id = -sent.nr;
        self.turns.insert(key.into(), Turn::default());
        id
    }

    /// Its agent has the text already, and the record can show it a moment later.
    pub fn began(&mut self, key: &str, text: String, named: Vec<Mentioned>, at: i64) {
        let sent = self.push(key, text, named, false, Choice::default(), at);
        // `gone` counts from the first look: `at` is Enter, and a start can take half a minute.
        (sent.id, sent.begins) = (Some(-sent.nr), true);
    }

    fn push(
        &mut self,
        key: &str,
        text: String,
        named: Vec<Mentioned>,
        now: bool,
        choice: Choice,
        at: i64,
    ) -> &mut Sent {
        self.sent_again(key, &text);
        self.count += 1;
        let shown = shown(&text, &named);
        let sent = Sent {
            nr: self.count,
            key: new_key(),
            plain: plain(&shown),
            shown,
            text,
            named,
            now,
            choice,
            at,
            near: now,
            begins: now,
            here: true,
            ..Sent::default()
        };
        self.sent.entry(key.into()).or_default().push_mut(sent)
    }

    pub fn starting(&self, key: &str) -> Option<&Another> {
        self.sent.get(key)?.iter().find(|s| s.starts())?.start.as_ref().map(|(another, _)| another)
    }

    /// Who began this session in place of another agent, and with what.
    pub fn came(&self, key: &str) -> Option<&Another> {
        self.came.get(key)
    }

    /// Whether such a turn is still to run.
    pub fn begins(&self, key: &str) -> bool {
        self.turns.get(key).is_some_and(|turn| !turn.ran)
    }

    /// From Enter until the turn of that message runs, its session works: a program that starts, and one that has just opened
    /// the session, would else show as finished or ready. `sessions` are as the engine says them.
    pub fn show_turns(&mut self, sessions: &mut [Arc<Session>], now: i64) {
        self.turns.retain(|key, turn| {
            // It stands there once for each of its projects.
            let its = || sessions.iter().position(|session| session.is(key));
            let Some(state) = its().map(|ix| sessions[ix].itself().state) else { return !turn.went };
            match state {
                State::Working | State::NeedsYou | State::Stopping => turn.ran = true,
                State::Elsewhere | State::Looking | State::Unknown => return true,
                State::Ready | State::Limit | State::Failed | State::Closed if turn.ran => return false,
                _ => {}
            }
            // So short that nobody saw it, or it never began.
            if turn.went && !turn.ran && now - *turn.since.get_or_insert(now) >= SOON {
                return false;
            }
            for session in sessions.iter_mut().filter(|session| !turn.ran && session.is(key)) {
                let session = Arc::make_mut(session);
                let itself = match &mut session.speaks {
                    Some(speaks) => &mut Arc::make_mut(speaks).newest,
                    None => session,
                };
                (itself.state, itself.paused, itself.stops) = (State::Working, None, true);
            }
            true
        });
    }

    fn begun(&mut self, key: &str, id: i64) -> Option<&mut Start> {
        let sent = self.sent.get_mut(key)?.iter_mut().find(|s| s.nr == -id && s.starts())?;
        sent.start.as_mut().map(|(_, start)| start)
    }

    pub fn runs(&mut self, key: &str, id: i64) {
        self.begun(key, id).into_iter().for_each(|start| *start = Start::Runs);
    }

    /// The text stands on the tray with the reason, unless the agent has it. Those behind it come back into the box.
    pub fn did_not_start(&mut self, key: &str, id: i64, why: String) {
        // Without it the session is there already, and says itself what went wrong.
        let Some(another) = self.starting(key).cloned() else { return };
        let Some(start) = self.begun(key, id) else { return };
        let runs = std::mem::replace(start, Start::Failed(why.clone())) == Start::Runs;
        if runs {
            self.take_failed(key, id);
            self.trouble(key, why);
        }
        self.turns.remove(key);
        // Who was chosen still is, with the mode that the page showed, so that the next try is the same as this one.
        self.others.insert(key.into(), another);
        self.back(key, |s| s.nr > -id);
    }

    /// The words of one that did not start with another account of the same agent, and what was chosen for them.
    pub fn for_account(&self, key: &str, id: i64, agent: Agent) -> Option<(Another, String)> {
        let sent = self.sent.get(key)?.iter().find(|s| s.nr == -id && s.failed())?;
        let (another, _) = sent.start.as_ref().filter(|(another, _)| another.agent == agent)?;
        Some((another.clone(), sent.text.clone()))
    }

    pub fn take_failed(&mut self, key: &str, id: i64) -> Option<(Another, String, Vec<Mentioned>)> {
        let sent = self.sent.get_mut(key)?.extract_if(.., |s| s.nr == -id && s.failed()).next()?;
        sent.start.map(|(another, _)| (another, sent.text, sent.named))
    }

    /// Another session goes on with the work of this one. It gets what waits in the box, the text that began it and those
    /// behind that. With another account it can be the same session, which got what was chosen for it with that text.
    pub fn move_to(&mut self, from: &str, to: &str) {
        self.others.remove(from);
        if let Some(turn) = self.turns.remove(from) {
            self.turns.insert(to.into(), Turn { went: true, ..turn });
        }
        if from == to {
            self.drop_model(from);
            self.drop_mode(from);
        }
        if let Some(text) = self.texts.remove(from) {
            self.give_back(to, &text);
        }
        if let Some(aside) = self.aside.remove(from) {
            self.aside.entry(to.into()).or_default().extend(aside);
        }
        let Some(list) = self.sent.get_mut(from) else { return };
        if let Some(sent) = list.iter().find(|s| from == to && s.starts())
            && let Some(mode) = sent.start.as_ref().and_then(|(another, _)| another.mode.as_ref())
        {
            self.turned.insert(to.into(), (mode.id.clone(), sent.at));
        }
        if let Some((another, _)) = list.iter().find(|s| from != to && s.starts()).and_then(|s| s.start.as_ref()) {
            self.came.insert(to.into(), another.clone());
        }
        let mut its = false;
        let moves = |s: &mut Sent| {
            if s.starts() {
                // From now on it is like a follow-up that the agent took.
                (its, s.id, s.begins) = (true, Some(-s.nr), true);
            }
            its || s.failed()
        };
        let moved: Vec<_> = list.extract_if(.., moves).collect();
        self.sent.entry(to.into()).or_default().extend(moved);
    }

    /// True when nobody brings the texts of this session to the queue yet. The caller does then, until `next` has none.
    pub fn bring(&mut self, key: &str) -> bool {
        self.brings.insert(key.into())
    }

    /// With the key that the row gets.
    pub fn next(&mut self, key: &str) -> Option<(String, Next)> {
        let mut own = self.sent.get(key).into_iter().flatten().take_while(|s| !s.starts());
        let next = own.find(|s| s.unqueued()).map(|s| {
            let next = Next { text: s.text.clone(), named: s.named.clone(), now: s.now, choice: s.choice.clone() };
            (s.key.clone(), next)
        });
        if next.is_none() {
            self.brings.remove(key);
        }
        next
    }

    /// `whole` is all that the agent gets.
    pub fn queued(&mut self, key: &str, id: i64, whole: &str) {
        let Some(list) = self.sent.get_mut(key) else { return };
        // The queue can have been looked at in between, and then `look` found it by its key already.
        let at = list.iter().position(|s| s.id == Some(id)).or_else(|| list.iter().position(Sent::unqueued));
        if let Some(sent) = at.map(|ix| &mut list[ix]) {
            (sent.id, sent.shown) = (Some(id), cleaned(whole));
            sent.plain = plain(&sent.shown);
        }
    }

    /// `next` was refused, so those behind it come back too.
    pub fn came_back(&mut self, key: &str, why: String) {
        let starts = self.sent.get(key).into_iter().flatten().find(|s| s.starts()).map(|s| s.nr);
        self.back(key, |s| starts.is_none_or(|starts| s.nr < starts));
        self.stays(key);
        self.trouble(key, why);
        // While a follow-up is changed, the box has the words of that one.
        if !self.edits.contains_key(key) {
            self.is_about_box(key);
        }
    }

    fn back(&mut self, key: &str, these: impl Fn(&Sent) -> bool) {
        let Some(list) = self.sent.get_mut(key) else { return };
        let texts: Vec<_> = list.extract_if(.., |s| s.unqueued() && these(s)).map(|s| s.text).collect();
        self.give_back(key, &joined(texts.iter().map(String::as_str)));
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

    pub fn forget(&mut self, key: &str, id: i64) {
        self.stays(key);
        if let Some(list) = self.sent.get_mut(key) {
            list.retain(|s| s.id != Some(id));
        }
    }

    /// Before each read of the queue.
    pub fn known(&mut self, key: &str) -> Known {
        self.reads += 1;
        let ids = self.sent.get(key).into_iter().flatten().filter_map(|s| s.id);
        Known { newest: ids.max().unwrap_or(0), nr: self.reads }
    }

    /// The record seems to have one that still waits by the last read of this queue. Either its agent has just got it, or
    /// somebody else said the same words: only a new read tells. False once one began.
    pub fn in_doubt(&self, key: &str, queue: &[Followup]) -> bool {
        let waits = |id| queue.iter().any(|q| Some(q.id) == id && !q.sending);
        let mut list = self.sent.get(key).into_iter().flatten();
        list.any(|s| s.seen.is_some_and(|(nr, _)| nr == self.reads) && waits(s.id))
    }

    /// On the tray while it waits for something or needs the person, and in the conversation from the moment on that
    /// the agent takes it. Never in both, and never nowhere. What another agent session wrote is in the conversation
    /// from the first moment and never on the tray, which belongs to the person (issue 118).
    pub fn look(&mut self, look: &Look) -> (Vec<Followup>, Vec<Pending>) {
        let Look { session, queue, known, now, .. } = *look;
        let edited = self.edits.get(&session.id).map(|edit| edit.followup);
        // By id and by key, as a queue and a conversation can be long and this runs with each change of either (issue 127).
        // Backwards, so that the first one with an id wins, as with a search.
        let rows: HashMap<_, _> = queue.iter().rev().map(|q| (q.id, q)).collect();
        let row = |id: Option<i64>| rows.get(&id?).copied();
        let by_id = |list: &[Sent]| -> HashMap<_, _> {
            list.iter().enumerate().rev().filter_map(|(ix, s)| Some((s.id?, ix))).collect()
        };
        let list = self.sent.entry(session.id.clone()).or_default();
        let had = by_id(list);
        for q in queue.iter().filter(|q| q.by.is_some() || q.from.is_none() && q.failed.is_none()) {
            if let Some(&ix) = had.get(&q.id) {
                let sent = &mut list[ix];
                if sent.shown != q.text {
                    (sent.shown, sent.plain) = (q.text.clone(), plain(&q.text));
                }
                continue;
            }
            let words = plain(&q.text);
            // It was saved before `queued` heard of it.
            let ours = |s: &&mut Sent| s.unqueued() && q.key.as_ref().is_some_and(|key| *key == s.key);
            if let Some(sent) = list.iter_mut().find(ours) {
                (sent.id, sent.shown, sent.plain) = (Some(q.id), q.text.clone(), words);
                continue;
            }
            // The words of an agent are nobody's draft and begin no session, so they are only ever their own row.
            if q.by.is_none() {
                // With another account the session can stay the same, and the engine puts the text that begins it into its
                // queue, before or after `move_to`, which gives it an id below zero. It stays the one message.
                let began = |s: &Sent| s.start.is_some() && s.id.is_none_or(|id| id < 0);
                if let Some(sent) = list.iter_mut().find(|s| began(s) && !s.failed() && s.plain == words) {
                    (sent.id, sent.near) = (Some(q.id), true);
                    continue;
                }
            }
            self.count += 1;
            let at = q.at.unwrap_or(0);
            list.push(Sent {
                nr: self.count,
                id: Some(q.id),
                text: q.text.clone(),
                shown: q.text.clone(),
                plain: words,
                choice: q.choice.clone(),
                at,
                by: q.by.clone(),
                ..Sent::default()
            });
        }
        // What failed needs the person, and stands on the tray. What an agent wrote says it quietly where it stands.
        list.retain(|s| {
            let failed = s.by.is_none() && row(s.id).is_some_and(|q| q.failed.is_some());
            if failed
                && s.turned
                && self.turned.get(&session.id).is_some_and(|(mode, _)| s.choice.mode.as_ref() == Some(mode))
            {
                self.turned.remove(&session.id);
            }
            !failed
        });
        let left = |id: Option<i64>| row(id).is_none() && id.is_some_and(|id| id <= known.newest);
        list.retain(|s| !left(s.id) || s.id.is_some_and(|id| id < 0 || look.sent.contains(&id)));

        // Each message of the record is only one of ours. They can go out in another order than they were written in.
        let mut ours: Vec<_> = list.iter().filter_map(|s| Some(s.seen?.1)).collect();
        let mut places = None;
        // The engine says which message a row became, and no guess by words goes against that (issue 110). It links only
        // the rows of sessions on this device, as only this one reads their transcripts as they grow. For a session on
        // another device, of any version, the window still guesses by words: the status question sends no link yet (step
        // 5 of issue 110). A follow-up that an older device sends here is linked here like any other.
        let links: HashMap<i64, i64> =
            look.asked.into_iter().flatten().filter_map(|(key, _, row)| Some(((*row)?, *key))).collect();
        for sent in list.iter_mut() {
            let queued = row(sent.id);
            let left = left(sent.id);
            sent.gone = left.then(|| sent.gone.unwrap_or(now));
            let Some(asked) = look.asked else {
                sent.blind |= sent.after.is_none();
                continue;
            };
            // Taken before anybody looked, it can already be the last message.
            let there = match sent.blind {
                // shortcut: not when somebody said more behind it meanwhile. Compare the times when that happens.
                true => asked.last().is_some_and(|(_, words, _)| *words == sent.plain),
                false => left || queued.is_some_and(|q| q.sending),
            };
            let before = |back: usize| asked.len().checked_sub(back).map_or(i64::MIN, |ix| asked[ix].0);
            let after = *sent.after.get_or_insert_with(|| before(1 + usize::from(there)));
            // The queue was read again since, and it still waits: somebody else said the same words.
            let waits = queued.is_some_and(|q| !q.sending);
            let after = match sent.seen.take_if(|(nr, _)| waits && known.nr > *nr) {
                Some((_, key)) => {
                    ours.retain(|ours| *ours != key);
                    *sent.after.insert(key)
                }
                None => after,
            };
            let link = sent.id.and_then(|id| links.get(&id).copied());
            let wrong =
                |key: &i64| Some(*key) != link && (link.is_some() || links.values().any(|linked| linked == key));
            if let Some((_, key)) = sent.seen.take_if(|(_, key)| wrong(key)) {
                ours.retain(|ours| *ours != key);
            }
            if let (Some(key), None) = (link, sent.seen) {
                sent.seen = Some((self.reads, key));
                ours.push(key);
            }
            // The record can be read before the queue says that the agent has it.
            if sent.seen.is_none() {
                let places: &HashMap<_, _> = places.get_or_insert_with(|| {
                    asked.iter().enumerate().rev().map(|(ix, (key, _, _))| (*key, ix)).collect()
                });
                let from = places.get(&after).map_or(0, |ix| ix + 1);
                let mut new = asked[from..]
                    .iter()
                    .filter(|(key, _, row)| row.is_none() && !ours.contains(key) && !self.over.contains(key));
                let same = new.clone().find(|(_, words, _)| *words == sent.plain);
                // The agent can have changed the words, as it does with a command. Else the next message is only ours when it
                // began the session, or after a while: the words of somebody else can be written down before it.
                let begins = sent.id.is_some_and(|id| id < 0);
                let other = sent.gone.is_some_and(|at| begins || sent.is_command() || now - at >= SOON);
                let found = same.or_else(|| new.next().filter(|_| other));
                sent.seen = found.map(|(key, _, _)| (self.reads, *key));
                ours.extend(sent.seen.map(|(_, key)| key));
            }
        }
        for sent in list.iter_mut().filter(|s| !s.turned && s.by.is_none()) {
            sent.turned = sent.gone.is_some() || row(sent.id).is_some_and(|q| q.sending);
            if let Some(mode) = sent.choice.mode.clone().filter(|_| sent.turned) {
                self.turned.insert(session.id.clone(), (mode, now));
            }
        }
        // No record has to show a command.
        let long = |s: &Sent| if s.is_command() { SOON } else { SHOWS };
        list.retain(|s| match (s.gone, s.seen) {
            (None, _) => true,
            (_, Some((_, key))) => {
                self.over.insert(key);
                false
            }
            (Some(at), None) => now - at < long(s) || s.start.is_some(),
        });

        // With another account the same agent goes on, mostly in this same session, so nobody else does.
        let same = |another: &Another| session.agent == Some(another.agent);
        let pending = |s: &Sent, taken: bool| Pending {
            key: -s.nr,
            text: s.shown.clone(),
            // A step of the agent can take minutes. Only where its start hangs, that is trouble (issue 101).
            says: if !taken && now - s.at >= PATIENCE { LONGER.into() } else { String::new() },
            taken,
            begins: s.begins,
            at: s.at,
            goes_on: s.start.as_ref().filter(|(another, _)| !same(another)).map(|(another, _)| another.agent),
            by: s.by.clone(),
            waits: None,
            local: String::new(),
        };
        let others = |s: &Sent| s.start.as_ref().is_some_and(|(another, _)| !same(another));
        let mut said: Vec<Pending> = list.iter().filter(|s| s.gone.is_some()).map(|s| pending(s, !others(s))).collect();
        let free = free(session);
        let mut waits = false;
        let mut tray = Vec::new();
        let at = by_id(list);
        for q in queue {
            let Some(sent) = at.get(&q.id).map(|&ix| &mut list[ix]) else {
                // The rest is a text that was just saved, which stands below as a new one.
                if q.from.is_some() || q.failed.is_some() {
                    waits |= q.failed.is_none();
                    tray.push(q.clone());
                }
                continue;
            };
            let taken = q.given.is_some() || (q.sending && session.state != State::Elsewhere);
            if sent.seen.is_some() {
                continue;
            }
            // Words of an agent are in no queue of the person: they never go to the tray and send nothing there. That a
            // step takes long is no news about them either (issue 118).
            if sent.by.is_some() {
                sent.near = true;
                let late = q.failed.is_some() || !taken && now - sent.at >= SOON;
                let waits = late.then(|| Waiting {
                    id: q.id,
                    failed: q.failed.is_some(),
                    removable: !q.sending,
                    ..Waiting::default()
                });
                said.push(Pending { waits, ..pending(sent, taken) });
                continue;
            }
            // What the agent asks first can keep it for long.
            let (soon, asks) = (now - sent.at < SOON, session.needs_you.is_some());
            let stays = if sent.near { soon || free && now - sent.at < SHOWS } else { soon && free && !waits };
            sent.near = edited != Some(q.id) && (taken || !asks && stays);
            sent.begins |= sent.near && free;
            waits |= !taken;
            if sent.near {
                said.push(pending(sent, taken));
            } else {
                tray.push(q.clone());
            }
        }
        for sent in list.iter_mut().filter(|s| s.gone.is_none() && row(s.id).is_none()) {
            match &sent.start {
                Some((_, Start::Failed(why))) => {
                    tray.push(Followup { failed: Some(why.clone()), sending: false, ..on_tray(sent) });
                    continue;
                }
                _ if sent.seen.is_some() => continue,
                // Whatever the present agent does, the other one begins at once.
                Some(_) => {
                    waits = true;
                    said.push(pending(sent, false));
                    continue;
                }
                None => {}
            }
            sent.near |= free && !waits;
            sent.begins |= sent.near && free;
            waits = true;
            if sent.near {
                said.push(pending(sent, false));
            } else {
                tray.push(on_tray(sent));
            }
        }
        // Those that stand there already stay before the new ones.
        let stood: HashMap<_, _> = list.iter().filter_map(|s| Some((-s.nr, s.place?))).collect();
        said.sort_by_key(|p| stood.get(&p.key).copied().unwrap_or(usize::MAX));
        let places: HashMap<_, _> = said.iter().enumerate().rev().map(|(ix, p)| (p.key, ix)).collect();
        for sent in list.iter_mut() {
            sent.place = places.get(&-sent.nr).copied();
        }
        let failed = queue.iter().any(|q| q.from.is_none() && q.failed.is_some());
        self.settle(session, failed, now);
        self.settle_mode(session, failed, now);
        (tray, said)
    }
}

/// 16 random bytes in hex, the form that `take` in messaging gives a row that has none.
fn new_key() -> String {
    let random = std::collections::hash_map::RandomState::new();
    format!("{:016x}{:016x}", random.hash_one(0), random.hash_one(1))
}

/// How a text stands in the conversation before its agent has it.
pub fn shown(text: &str, named: &[Mentioned]) -> String {
    cleaned(&whole(text, named, |_| Err(String::new())).unwrap_or_else(|_| text.to_string()))
}

fn on_tray(sent: &Sent) -> Followup {
    Followup { id: -sent.nr, text: sent.shown.clone(), sending: true, ..Followup::default() }
}

fn free(session: &Session) -> bool {
    let rests = session.state == State::Ready || session.is_closed() && session.goes_on && !session.needs_app;
    rests && session.agents_working == 0 && session.blocked.is_none() && session.paused.is_none()
}
