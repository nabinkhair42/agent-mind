# 36: A card beside a session in the sidebar

**What to build:** Whoever rests the pointer on a session in the sidebar sees what it is about without opening it.

**Blocked by:** none. Built in `session-menu`, which changes the same rows

**Status:** claimed. Built and seen in pictures with made-up data, dark and light. What pictures cannot show is still open: the short rest, moving from row to row, and when the card goes

The owner found this in Codex on 25 December 2026 and wants it. Pin, Archive and the title that fades out are there already. The card is new, and takes the place of the tooltip with the whole title.

- [x] The card stands beside the row, level with its top, and covers no other row of the sidebar. Near the bottom of the window it moves up and stays whole
- [x] It shows the title on up to three lines, and how long ago something happened; below it at most two lines of the last message, or what the session needs from the person; then, below a line, the project, the computer and the agent, each with its icon
- [ ] It comes after a short rest and not while the pointer only passes. From one row to the next it changes without a new wait
- [ ] It goes when the pointer leaves the row, on a click, on scrolling, and while a menu is open. It never takes the pointer
- [ ] Pinned sessions, sessions of a teammate and sessions without any message look right, in light and dark

## Facts

- Measured in Codex: 300 px wide, corners of 12 px, 14 px of space inside, title and age on one line, two lines of text, a hairline, then rows of 28 px with an icon.
- Everything it shows is in `Session` already: `title`, `at`, `latest`, `needs_you`, `project`, `computer`, `agent`. Nothing new has to be read.
- `in_full` in `crates/desktop/src/ui/sidebar.rs` already places a tooltip beside a row.
