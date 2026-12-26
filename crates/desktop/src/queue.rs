//! The order of the follow-ups that wait for a session.

use crate::app::{Followup, Way};

/// Whether it can still change its place. What failed, is being sent or may have left stays where it is.
pub fn movable(followup: &Followup) -> bool {
    followup.failed.is_none() && !followup.sending && followup.to.as_ref().is_none_or(|(_, way)| *way == Way::Here)
}

/// Whether it can go into the running turn. A teammate's always waits, and a command is a turn of its own.
pub fn joins(followup: &Followup) -> bool {
    movable(followup)
        && followup.from.is_none()
        && followup.to.is_none()
        && !followup.text.trim_start().starts_with('/')
}

/// The waiting follow-up that this one stands before, once it moves to another row. None inside when that is the end.
/// None when nothing would change for the agent.
pub fn before(queue: &[Followup], from: usize, to: usize) -> Option<Option<i64>> {
    let id = queue.get(from).filter(|f| movable(f))?.id;
    let next = |others: Vec<&Followup>, at: usize| others.into_iter().skip(at).find(|f| movable(f)).map(|f| f.id);
    let others = || queue.iter().filter(|f| f.id != id).collect::<Vec<_>>();
    let wanted = next(others(), to);
    (wanted != next(others(), from)).then_some(wanted)
}

/// The row that a waiting follow-up goes to with one step up or down from the keyboard.
pub fn step(queue: &[Followup], from: usize, down: bool) -> Option<usize> {
    let free = |ix: &usize| movable(&queue[*ix]);
    queue.get(from).filter(|f| movable(f))?;
    if down { (from + 1..queue.len()).find(free) } else { (0..from).rev().find(free) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_follow_up_goes_before_the_next_one_that_waits() {
        let row = |id, sending, failed: Option<&str>, to| Followup {
            id,
            text: String::new(),
            from: None,
            failed: failed.map(Into::into),
            sending,
            given: None,
            unsure: false,
            hidden: false,
            editable: true,
            to,
            at: None,
            until: None,
        };
        let queue = [
            row(1, true, None, None),
            row(2, false, None, None),
            row(3, false, Some("no"), None),
            row(4, false, None, None),
            row(5, false, None, Some(("Ben".into(), Way::Here))),
        ];
        assert_eq!(
            [before(&queue, 1, 3), before(&queue, 1, 4), before(&queue, 4, 1)],
            [Some(Some(5)), Some(None), Some(Some(2))]
        );
        assert_eq!(
            [before(&queue, 1, 1), before(&queue, 1, 2), before(&queue, 0, 3), before(&queue, 2, 0)],
            [None; 4],
            "nothing changes, or it cannot move"
        );
        assert_eq!(
            [step(&queue, 1, true), step(&queue, 3, false), step(&queue, 1, false), step(&queue, 4, true)],
            [Some(3), Some(1), None, None]
        );
        assert!(!movable(&row(6, false, None, Some(("Ben".into(), Way::Leaving)))));
        let command = Followup { text: "/compact".into(), ..row(7, false, None, None) };
        assert_eq!(
            queue.iter().chain([&command]).map(joins).collect::<Vec<_>>(),
            [false, true, false, true, false, false],
            "sending, failed, for Ben, a command"
        );
    }
}
