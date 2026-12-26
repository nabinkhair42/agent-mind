//! The rows of the tab Agents: working agents on top, and the others folded.

use crate::graph::{SubAgent, SubAgentState};
use std::collections::HashMap;

/// `ix` is a place in the list of agents.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Line {
    /// How many work.
    Working(usize),
    Agent {
        ix: usize,
        depth: usize,
    },
    Fold {
        state: SubAgentState,
        count: usize,
        open: bool,
    },
}

/// `folds` says what the person opened or closed. Until then the finished ones are open only when no agent works.
pub fn lines(agents: &[SubAgent], folds: &HashMap<SubAgentState, bool>) -> Vec<Line> {
    let places: HashMap<&str, usize> = agents.iter().enumerate().map(|(ix, agent)| (agent.id.as_str(), ix)).collect();
    let above: Vec<Option<usize>> = agents.iter().map(|agent| places.get(agent.parent.as_deref()?).copied()).collect();
    let working = agents.iter().filter(|agent| agent.state == SubAgentState::Working).count();
    // A working agent stands below the ones that lead it, also when those have finished.
    let mut on_top = vec![false; agents.len()];
    for ix in (0..agents.len()).filter(|ix| agents[*ix].state == SubAgentState::Working) {
        let mut next = Some(ix);
        while let Some(ix) = next.filter(|ix| !std::mem::replace(&mut on_top[*ix], true)) {
            next = above[ix];
        }
    }
    let mut lines = Vec::new();
    if working > 0 {
        lines.push(Line::Working(working));
        lines.extend(tree(&above, &on_top));
    }
    for state in [SubAgentState::Finished, SubAgentState::Unknown] {
        let these: Vec<bool> =
            agents.iter().zip(&on_top).map(|(agent, on_top)| agent.state == state && !on_top).collect();
        let count = these.iter().filter(|these| **these).count();
        if count > 0 {
            let open = folds.get(&state).copied().unwrap_or(working == 0);
            lines.push(Line::Fold { state, count, open });
            lines.extend(open.then(|| tree(&above, &these)).into_iter().flatten());
        }
    }
    lines
}

/// Some of the agents, each followed by those it started. One whose lead is not among them stands for itself.
fn tree(above: &[Option<usize>], these: &[bool]) -> Vec<Line> {
    let mut below = vec![Vec::new(); above.len()];
    let (mut tops, mut others) = (Vec::new(), Vec::new());
    for ix in (0..above.len()).filter(|ix| these[*ix]) {
        match above[ix].filter(|lead| these[*lead]) {
            Some(lead) => {
                below[lead].push(ix);
                others.push(ix);
            }
            None => tops.push(ix),
        }
    }
    let (mut lines, mut seen) = (Vec::new(), vec![false; above.len()]);
    // The others are for a circle, which nothing rules out in what a teammate sends.
    for top in tops.into_iter().chain(others) {
        let mut next = vec![(top, 0)];
        while let Some((ix, depth)) = next.pop() {
            if !std::mem::replace(&mut seen[ix], true) {
                lines.push(Line::Agent { ix, depth });
                next.extend(below[ix].iter().rev().map(|ix| (*ix, depth + 1)));
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agents(list: &[(&str, &str, SubAgentState)]) -> Vec<SubAgent> {
        let agent = |&(id, parent, state): &(&str, &str, SubAgentState)| SubAgent {
            id: id.into(),
            task: id.into(),
            role: String::new(),
            state,
            started: 0,
            at: 0,
            started_on: String::new(),
            last_on: String::new(),
            parent: (!parent.is_empty()).then(|| parent.into()),
            files: 0,
            commits: 0,
            doing: None,
        };
        list.iter().map(agent).collect()
    }

    fn shown(agents: &[SubAgent], folds: &[(SubAgentState, bool)]) -> Vec<String> {
        let line = |line| match line {
            Line::Working(count) => format!("{count} working"),
            Line::Agent { ix, depth } => format!("{}{}", ">".repeat(depth), agents[ix].task),
            Line::Fold { state, count, open } => format!("{count} {state:?} {open}"),
        };
        lines(agents, &folds.iter().copied().collect()).into_iter().map(line).collect()
    }

    #[test]
    fn working_agents_stand_on_top_below_the_ones_that_lead_them() {
        use SubAgentState::{Finished, Unknown, Working};
        let all = agents(&[
            ("b", "a", Working),
            ("w", "", Working),
            ("a", "", Finished),
            ("d", "c", Finished),
            ("c", "", Finished),
            ("lost", "a", Unknown),
        ]);
        assert_eq!(shown(&all, &[]), ["2 working", "w", "a", ">b", "2 Finished false", "1 Unknown false"]);
        assert_eq!(
            shown(&all, &[(Finished, true), (Unknown, true)])[4..],
            ["2 Finished true", "c", ">d", "1 Unknown true", "lost"]
        );
        // When none works, there is nothing to hide the others behind.
        assert_eq!(shown(&all[2..5], &[]), ["3 Finished true", "a", "c", ">d"]);
        assert_eq!(shown(&all[2..5], &[(Finished, false)]), ["3 Finished false"]);
        assert!(shown(&[], &[]).is_empty());
        let circle = agents(&[("a", "b", Working), ("b", "a", Working), ("c", "c", Finished)]);
        assert_eq!(shown(&circle, &[]), ["2 working", "a", ">b", "1 Finished false"]);
        assert_eq!(shown(&circle, &[(Finished, true)])[4..], ["c"]);
    }
}
