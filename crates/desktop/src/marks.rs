//! The marks beside a conversation, one for each question: which one is in view, and which of them have room.
//! Places in the column are counted in marks, not in pixels.

use crate::graph::Question;
use std::ops::Range;

/// This many marks stay between the one that matters and the end of the column, where marks fade out.
const AHEAD: f32 = 4.;

/// What the conversation shows of its questions, by their keys.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Seen {
    /// The question being read, and the next one. Neither is known when no loaded message is a question.
    pub now: Option<i64>,
    pub next: Option<i64>,
    /// The question itself is no longer on the screen, only its answer.
    pub passed: bool,
    /// The view is at the end of the conversation.
    pub end: bool,
}

/// Adds what was read since. It starts with the last question known, because its answer may have come only now.
pub fn grow(known: &mut Vec<Question>, new: Vec<Question>) {
    if let Some(first) = new.first() {
        let same = known.iter().rposition(|q| q.key == first.key).unwrap_or(known.len());
        known.truncate(same);
        known.extend(new);
    }
}

/// The question in view.
pub fn here(questions: &[Question], seen: Seen) -> Option<usize> {
    let place = |key| questions.iter().rposition(|q| q.key == key);
    match (seen.now, seen.next) {
        (Some(now), _) => place(now),
        (None, Some(next)) => place(next).map(|ix| ix.saturating_sub(1)),
        // The loaded messages are all one long answer.
        (None, None) => questions.len().checked_sub(1).filter(|_| seen.end),
    }
}

/// Where a step goes. The first one back from the middle of an answer goes to its own question.
pub fn step(count: usize, here: Option<usize>, passed: bool, by: isize) -> Option<usize> {
    let here = here?;
    if passed && by < 0 { Some(here) } else { here.checked_add_signed(by).filter(|ix| *ix < count) }
}

/// How far the column is scrolled, kept within its ends.
pub fn within(scroll: f32, fit: f32, count: usize) -> f32 {
    scroll.min(count as f32 - fit).max(0.)
}

/// Scrolls no further than it takes to show a mark with a few others around it.
pub fn show(ix: usize, scroll: f32, fit: f32, count: usize) -> f32 {
    let ix = ix as f32;
    within(scroll.max(ix + 1. + AHEAD - fit).min(ix - AHEAD), fit, count)
}

/// The marks to draw.
pub fn drawn(scroll: f32, fit: f32, count: usize) -> Range<usize> {
    scroll as usize..((scroll + fit).ceil() as usize).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(keys: &[i64]) -> Vec<Question> {
        keys.iter().map(|&key| Question { key, ..Question::default() }).collect()
    }

    #[test]
    fn a_question_that_got_its_answer_is_replaced() {
        let mut known = asked(&[1, 2, 3]);
        grow(&mut known, vec![]);
        let answered = Question { key: 3, answer: "Done".into(), ..Question::default() };
        grow(&mut known, vec![answered, asked(&[4]).remove(0)]);
        assert_eq!(
            known.iter().map(|q| (q.key, q.answer.as_str())).collect::<Vec<_>>(),
            [(1, ""), (2, ""), (3, "Done"), (4, "")]
        );
    }

    #[test]
    fn the_question_in_view_is_the_one_being_answered() {
        let all = asked(&[10, 20, 30]);
        let seen = |now, next, end| here(&all, Seen { now, next, end, passed: false });
        assert_eq!(seen(Some(20), Some(30), false), Some(1));
        // Its answer is loaded, but not the question.
        assert_eq!(seen(None, Some(30), false), Some(1));
        assert_eq!(seen(None, Some(10), false), Some(0));
        assert_eq!(seen(None, None, true), Some(2));
        assert_eq!(seen(None, None, false), None);
        // It was asked a moment ago and is not in the list yet.
        assert_eq!(seen(Some(40), None, true), None);
    }

    #[test]
    fn steps_stop_at_the_ends() {
        assert_eq!(
            [step(3, Some(1), false, -1), step(3, Some(1), true, -1), step(3, Some(1), true, 1)],
            [Some(0), Some(1), Some(2)]
        );
        assert_eq!([step(3, Some(0), false, -1), step(3, Some(2), false, 1), step(3, None, false, 1)], [None; 3]);
    }

    #[test]
    fn the_column_follows_and_draws_only_what_fits() {
        // Everything fits.
        assert_eq!((show(4, 0., 5., 5), drawn(0., 5., 5)), (0., 0..5));
        assert_eq!(show(1999, 0., 64., 2000), 1936.);
        assert_eq!(drawn(1936., 64., 2000), 1936..2000);
        assert_eq!((show(1000, 1936., 64., 2000), show(1000, 0., 64., 2000)), (996., 941.));
        // It is in view already.
        assert_eq!(show(1000, 960.5, 64., 2000), 960.5);
        assert_eq!(drawn(960.5, 64., 2000), 960..1025);
        assert_eq!([within(-3., 64., 2000), within(5000., 64., 2000), within(3., 64., 10)], [0., 1936., 0.]);
    }
}
