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
    Claim(usize),
    /// The agent has it, so it leaves the queue.
    Taken(usize),
    /// The agent wrote it down.
    Write(usize),
    /// Somebody else removed it while it waited.
    Remove(usize),
    ReadQueue,
    ReadRecord,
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
    drafts: Drafts,
    queue: Vec<Followup>,
    known: i64,
    record: Vec<(i64, Arc<str>)>,
    now: i64,
}

impl World {
    fn steps(&self) -> Vec<Step> {
        let mut steps = vec![Step::ReadQueue, Step::ReadRecord];
        if self.all.len() < 2 {
            steps.push(Step::Enter);
        }
        if self.now == 0 {
            steps.push(Step::Pass);
        }
        for (ix, one) in self.all.iter().enumerate() {
            // `bring` takes one after the other, and so does the agent.
            let before = ix.checked_sub(1).map(|ix| self.all[ix]);
            let over = before.is_none_or(|one| matches!(one.row, Row::Sent | Row::Removed));
            let told = before.is_none_or(|one| one.written || one.row == Row::Removed);
            match one.row {
                Row::None if before.is_none_or(|one| one.number) => steps.push(Step::Row(ix)),
                Row::Waits if over => steps.extend([Step::Claim(ix), Step::Remove(ix)]),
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
            }
            Step::Row(ix) => self.all[ix].row = Row::Waits,
            Step::Number(ix) => {
                self.all[ix].number = true;
                self.drafts.queued("s", id(ix), WORDS);
            }
            Step::Claim(ix) => self.all[ix].row = Row::Sending,
            Step::Taken(ix) => self.all[ix].row = Row::Sent,
            Step::Write(ix) => self.all[ix].written = true,
            Step::Remove(ix) => self.all[ix].row = Row::Removed,
            Step::ReadQueue => {
                self.known = self.drafts.newest("s");
                let rows = self.all.iter_mut().enumerate().filter_map(|(ix, one)| {
                    one.heard = one.row == Row::Removed;
                    let row = Followup { id: id(ix), text: WORDS.into(), at: Some(0), ..Followup::default() };
                    match one.row {
                        Row::Waits => Some(row),
                        Row::Sending => Some(Followup { sending: true, given: Some(Given::NotStarted), ..row }),
                        _ => None,
                    }
                });
                self.queue = rows.collect();
            }
            Step::ReadRecord => {
                let written = self.all.iter().enumerate().filter(|(_, one)| one.written);
                self.record = std::iter::once((3, plain("hello")))
                    .chain(written.map(|(ix, _)| (ix as i64 + 20, plain(WORDS))))
                    .collect();
            }
            Step::Pass => self.now += 11,
        }
    }

    /// How often the words stand on the screen, and how often they should.
    fn look(&mut self, state: State) -> (usize, usize) {
        let session: Session = session("s", 0, state);
        let look = Look {
            session: &session,
            queue: &self.queue,
            known: self.known,
            asked: Some(&self.record),
            today: "",
            now: self.now,
        };
        let (tray, said) = self.drafts.look(&look);
        let written = self.record.iter().filter(|(_, words)| **words == *WORDS).count();
        (tray.len() + said.len() + written, self.all.iter().filter(|one| !one.heard).count())
    }

    fn key(&self) -> String {
        format!("{:?} {:?} {} {:?} {} {:?}", self.all, self.queue, self.known, self.record, self.now, self.drafts.sent)
    }
}

/// Breadth first, so the first order that is found is one of the shortest.
#[test]
#[ignore = "it fails until the next change of `look`"]
fn a_message_stands_once_in_every_order_of_what_the_window_hears() {
    for state in [State::Ready, State::Working] {
        let mut start = World::default();
        start.go(Step::ReadRecord);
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
                    let (is, should) = world.look(state);
                    orders += 1;
                    if is != should {
                        wrong.push((is, should, way));
                    } else if seen.insert(world.key()) {
                        next.push((world, way));
                    }
                }
            }
            open = next;
        }
        eprintln!("{state:?}: {} worlds, {orders} steps, {} wrong", seen.len(), wrong.len());
        for (is, should, way) in wrong.iter().take(12) {
            eprintln!("  {is} instead of {should}: {way:?}");
        }
        assert!(wrong.is_empty());
    }
}
