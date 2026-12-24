# 28: Marks along the conversation

**What to build:** In a long session a person jumps between the things they asked, with one short line for each at the left of the conversation, as in Codex.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] One mark for each message a person sent, also a teammate's, by the rule that the blue bubbles use
- [x] The sizes, distances, growth and fade are those measured in Codex
- [x] A card beside the mark has the question on one line and up to three lines of the answer. A secret is a bar there too
- [x] A click, Enter, or Alt+Page Up and Alt+Page Down go to a question, and read only when it is not loaded
- [x] The mark of the question in view is darker, also while the pointer is on another
- [x] Every question of a very long session can be reached: the column follows the conversation, scrolls under the pointer and fades out where it goes on
- [x] No marks for one question, or without room beside the text, and nothing moves because of them
- [x] The questions of 10,000 messages are read in less than 30 ms, and only the new ones when a session grows
- [x] Works by keyboard and in both looks

## Facts

- The code is `crates/desktop/src/ui/marks.rs` for the drawing, `crates/desktop/src/marks.rs` for what it decides, and `questions` in `crates/engine/src/graph.rs`.
- The query relies on a message and its `said_in` edge having the same time. Test data that leaves the time of the edge empty makes it read everything each time.
- The question in view is the last one that starts in the first quarter of the page. At the end of the conversation it is the last one, and after a jump the one jumped to, because the last ones cannot be scrolled to the top.
- The kit's list takes the wheel before any other part hears of it, so the column covers the list while it can scroll itself.
- Measured on a busy Mac, release build, warm files: 10,000 messages with 2,000 questions take about 8 ms, and 9,000 messages with 4,500 questions in a graph of 135,000 messages take about 19 ms. Only the new ones take about 0.02 ms.
- A frame while scrolling 2,000 questions took 0.9 ms in the middle and 3.1 ms at most. The marks add nothing that can be measured.

## Left out

- The bookmark that Codex has in the card.
- An answer with a secret stays on one line in the card, as `secret::lines` does everywhere.
- Not tried: a screen reader, reduced motion, a teammate's shared session, Windows and Linux.
