use crate::app::{Followup, Way};
use crate::graph::Agent;
use crate::pictures;

/// What failed, is being sent or may have left stays where it is.
pub fn movable(followup: &Followup) -> bool {
    followup.failed.is_none() && !followup.sending && followup.to.as_ref().is_none_or(|(_, way)| *way == Way::Here)
}

/// A command is a turn of its own. Kiro and Grok Build can only take words into a running turn.
pub fn joins_turn(agent: Option<Agent>, text: &str) -> bool {
    !text.trim_start().starts_with('/')
        && (!matches!(agent, Some(Agent::Kiro | Agent::Grok)) || pictures::taken(text).1.is_empty())
}

pub fn joins(agent: Option<Agent>, followup: &Followup) -> bool {
    let there = followup.to.as_ref().is_some_and(|(_, way)| *way == Way::There);
    (movable(followup) || there && followup.failed.is_none() && !followup.sending)
        && followup.from.is_none()
        && joins_turn(agent, &followup.text)
}

/// The one that it stands before once it moves. None inside at the end, None when nothing changes for the agent.
pub fn before(queue: &[Followup], from: usize, to: usize) -> Option<Option<i64>> {
    let id = queue.get(from).filter(|f| movable(f))?.id;
    let next = |others: Vec<&Followup>, at: usize| others.into_iter().skip(at).find(|f| movable(f)).map(|f| f.id);
    let others = || queue.iter().filter(|f| f.id != id).collect::<Vec<_>>();
    let wanted = next(others(), to);
    (wanted != next(others(), from)).then_some(wanted)
}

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
            failed: failed.map(Into::into),
            sending,
            editable: true,
            to,
            ..Followup::default()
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
            queue.iter().chain([&command]).map(|f| joins(None, f)).collect::<Vec<_>>(),
            [false, true, false, true, true, false],
            "sending, failed, a command"
        );
        let there = row(8, false, None, Some(("Ben".into(), Way::There)));
        assert!(joins(None, &there) && !movable(&there));
    }

    #[test]
    fn a_picture_waits_for_its_own_turn_only_where_it_has_to() {
        let text = pictures::with("Look", &[format!("/made/agentmind-{:032x}.png", 1)]);
        let row = Followup { text, ..Followup::default() };
        for agent in [Agent::Kiro, Agent::Grok] {
            assert!(!joins(Some(agent), &row));
            assert!(joins_turn(Some(agent), "Look"));
        }
        assert!(joins(Some(Agent::Antigravity), &row));
    }
}
