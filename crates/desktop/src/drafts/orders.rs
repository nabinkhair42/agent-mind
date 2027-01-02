//! What happens to a message reaches the window over two ways, the queue and the record, each read at its own time. So
//! this goes through all orders, for two messages with the same words, and looks after each step.

use super::*;
use crate::app::{Choice, Given};
use crate::graph::{Session, State};
use crate::kept::tests::session;
use std::collections::HashSet;

const WORDS: &str = "go on";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    /// Enter in this window.
    Enter,
    /// The queue has the row.
    Row(usize),
    /// The window hears the number of that row.
    Number(usize),
    /// The second one can go before the first, with "Send now".
    Claim(usize),
    /// The agent has it, so it leaves the queue.
    Taken(usize),
    /// The agent wrote it down.
    Write(usize),
    /// Somebody else removed it while it waited.
    Remove(usize),
    ReadQueue,
    ReadRecord,
    /// Somebody else says something else in this session, and that is written down.
    Other,
    /// More seconds than `SOON`.
    Pass,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Row {
    #[default]
    None,
    Waits,
    Sending,
    Sent,
    Removed,
}

#[derive(Clone, Copy, Debug, Default)]
struct Message {
    row: Row,
    number: bool,
    written: bool,
    /// The window read the queue after it was removed.
    heard: bool,
}

#[derive(Clone, Default)]
struct World {
    all: Vec<Message>,
    /// Of each message, given at Enter.
    keys: Vec<String>,
    /// In which order the agent got them.
    went: Vec<usize>,
    /// Those that stood in the conversation the last time, by their keys.
    stood: Vec<i64>,
    /// One went back to the tray, or changed its place.
    moved: bool,
    drafts: Drafts,
    queue: Vec<Followup>,
    sent: Vec<i64>,
    known: Known,
    /// None while the end of the conversation is not loaded.
    record: Option<Vec<Asked>>,
    /// One message only, and nobody else says anything: the page is not loaded at Enter, which takes a moment.
    short: bool,
    /// Before which message somebody else said something in between.
    other: Option<usize>,
    now: i64,
}

impl World {
    fn steps(&self) -> Vec<Step> {
        let mut steps = vec![Step::ReadQueue, Step::ReadRecord];
        if self.all.len() < if self.short { 1 } else { 2 } {
            steps.push(Step::Enter);
        }
        // With both, the words of somebody else are taken for ours, which the agent can have changed.
        if self.now == 0 && self.other.is_none() {
            steps.push(Step::Pass);
            steps.extend((!self.short).then_some(Step::Other));
        }
        for (ix, one) in self.all.iter().enumerate() {
            // `bring` takes one after the other, and the agent writes them down as they came.
            let before = ix.checked_sub(1).map(|ix| self.all[ix]);
            let told = self.went.iter().take_while(|went| **went != ix).all(|went| self.all[*went].written);
            match one.row {
                Row::None if before.is_none_or(|one| one.number) => steps.push(Step::Row(ix)),
                Row::Waits => steps.extend([Step::Claim(ix), Step::Remove(ix)]),
                Row::Sending => steps.push(Step::Taken(ix)),
                _ => {}
            }
            if one.row != Row::None && !one.number {
                steps.push(Step::Number(ix));
            }
            if matches!(one.row, Row::Sending | Row::Sent) && !one.written && told {
                steps.push(Step::Write(ix));
            }
        }
        steps
    }

    fn go(&mut self, step: Step) {
        let id = |ix: usize| ix as i64 + 7;
        match step {
            Step::Enter => {
                self.all.push(Message::default());
                self.drafts.leave("s", WORDS.into(), Vec::new(), false, Choice::default(), self.now);
                self.keys.extend(self.drafts.sent["s"].last().map(|s| s.key.clone()));
            }
            Step::Row(ix) => self.all[ix].row = Row::Waits,
            Step::Number(ix) => {
                self.all[ix].number = true;
                self.drafts.queued("s", id(ix), WORDS);
            }
            Step::Claim(ix) => {
                self.all[ix].row = Row::Sending;
                self.went.push(ix);
            }
            Step::Taken(ix) => self.all[ix].row = Row::Sent,
            Step::Write(ix) => self.all[ix].written = true,
            Step::Remove(ix) => self.all[ix].row = Row::Removed,
            Step::ReadQueue => {
                self.known = self.drafts.known("s");
                self.sent = (0..self.all.len()).filter(|ix| self.all[*ix].row == Row::Sent).map(id).collect();
                let keys = &self.keys;
                let rows = self.all.iter_mut().enumerate().filter_map(|(ix, one)| {
                    one.heard |= one.row == Row::Removed && one.number;
                    // A read of the queue tells the window the number too, by the key of the message.
                    one.number |= matches!(one.row, Row::Waits | Row::Sending);
                    let key = Some(keys[ix].clone());
                    let row = Followup { id: id(ix), text: WORDS.into(), at: Some(0), key, ..Followup::default() };
                    match one.row {
                        Row::Waits => Some(row),
                        Row::Sending => Some(Followup { sending: true, given: Some(Given::NotStarted), ..row }),
                        _ => None,
                    }
                });
                self.queue = rows.collect();
            }
            Step::ReadRecord => {
                let mut record = vec![(3, plain("hello"), None)];
                let written = self.all.iter().filter(|one| one.written).count();
                record.extend((0..written).map(|ix| (ix as i64 * 2 + 20, plain(WORDS), None)));
                if let Some(at) = self.other {
                    record.insert(at + 1, (at as i64 * 2 + 19, plain("and this"), None));
                }
                self.record = Some(record);
            }
            Step::Other => self.other = Some(self.all.iter().filter(|one| one.written).count()),
            Step::Pass => self.now += 11,
        }
    }

    /// How often the words stand on the screen, and how often they should.
    fn look(&mut self, state: State) -> (usize, usize) {
        let session: Session = session("s", 0, state);
        let look = Look {
            session: &session,
            queue: &self.queue,
            sent: &self.sent,
            known: self.known,
            asked: self.record.as_deref(),
            today: "",
            now: self.now,
        };
        let (tray, said) = self.drafts.look(&look);
        let said: Vec<_> = said.iter().map(|p| p.key).collect();
        self.stood.retain(|key| said.contains(key) || tray.iter().any(|f| [f.id, 6 - f.id].contains(key)));
        self.moved = !said.starts_with(&self.stood);
        self.stood = said.clone();
        let Some(record) = &self.record else { return (0, 0) };
        let written = record.iter().filter(|(_, words, _)| **words == *WORDS).count();
        (tray.len() + said.len() + written, self.all.iter().filter(|one| !one.heard).count())
    }

    /// The same worlds have the same one. Of a read of the queue only counts which matches it came after.
    fn key(&self) -> String {
        let mut sent = self.drafts.sent.clone();
        let matched = sent.values_mut().flatten().filter_map(|one| one.seen.as_mut());
        matched.for_each(|(nr, _)| *nr = u64::from(self.known.nr > *nr));
        let (known, over) = (self.known.newest, &self.drafts.over);
        format!(
            "{:?} {:?} {known} {:?} {:?} {:?} {sent:?} {over:?}",
            self.all,
            self.queue,
            self.sent,
            self.record,
            (self.now, self.other, &self.went, &self.stood)
        )
    }
}

/// Breadth first, so the first order that is found is one of the shortest.
#[test]
fn a_message_stands_once_and_does_not_move_in_every_order_of_what_the_window_hears() {
    for (state, loaded) in [(State::Ready, true), (State::Working, true), (State::Ready, false)] {
        let mut start = World { short: !loaded, ..World::default() };
        if loaded {
            start.go(Step::ReadRecord);
        }
        let mut seen = HashSet::from([start.key()]);
        let mut open = vec![(start, Vec::new())];
        let (mut wrong, mut orders) = (Vec::new(), 0);
        while !open.is_empty() {
            let mut next = Vec::new();
            for (world, way) in open {
                for step in world.steps() {
                    let (mut world, mut way): (World, Vec<Step>) = (world.clone(), way.clone());
                    world.go(step);
                    way.push(step);
                    let found = world.look(state);
                    orders += 1;
                    if found.0 != found.1 || world.moved {
                        wrong.push((found, way));
                    } else if seen.insert(world.key()) {
                        next.push((world, way));
                    }
                }
            }
            open = next;
        }
        assert!(
            wrong.is_empty(),
            "{state:?} {loaded}, {} of {orders}: {:#?}",
            wrong.len(),
            &wrong[..wrong.len().min(5)]
        );
    }
}
