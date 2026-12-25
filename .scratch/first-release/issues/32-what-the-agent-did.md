# 32: How the conversation shows what the agent did

**What to build:** Between two messages a person sees at a glance what runs now, what changed, what failed and how long it took.

**Blocked by:** None

**Status:** finished on 25 December 2026, except for what runs right now, which is [issue 35](35-smooth-follow-ups.md)

The owner, on 25 December 2026: this part might need more rework, without a picture in mind yet. They said "traces"; the lead takes this to be the line "Worked for 4 min" and what opens below it.

- [x] Two different proposals, dark and light: closed, open, running, one failed step, 60 steps
- [x] The owner chose: on 25 December 2026 they said to take Codex as the reference for every such decision, which is A
- [x] It is built, and `docs/design.md` describes it

## The two proposals

Drawn on 25 December 2026, in `.local/lead/for-owner/` on the owner's Mac, 34 to 37.

- **A, one line (recommended):** "Worked for 4 min · 3 files +82 −27 · 1 commit". It opens to the steps in their order. A failed command is red and shows its last lines where it happened. While the agent works, one row says what runs now.
- **B, a panel:** as on the board, sorted by kind: failed, changed, ran, committed, agents, looked at. Quicker to scan when open, but it loses the order and puts a box between every two messages.

The reader keeps only the time, the files and the commits between two messages today. Commands, failures, searches, durations, lines for each stretch and what runs now must be read for each agent first, through the secret filter. "Worked for 4 min · 3 files · 1 commit" is possible without that.
