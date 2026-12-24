# 26: The composer and the queued follow-ups

**What to build:** Writing a follow-up feels as good as in Codex, and a person sees at a glance what waits, what was refused, and what they can do about it.

**Blocked by:** None (can start immediately)

**Status:** claimed

The owner: the composer "is not that great", and the queued messages "don't look like that" in Codex.

- [ ] How Codex and two other great coding apps show the composer and queued messages was looked up, with links and measured sizes, before drawing
- [ ] Queued follow-ups sit apart from the box where a person writes, in their order, each on one line that can open
- [ ] A waiting follow-up can be changed and removed until it is sent. One that is being sent cannot
- [ ] A failed one says why, and can be sent again or removed
- [ ] The box grows with the text up to a limit, then scrolls. The send button is clearly a button in every state
- [ ] Working, needs you, cannot receive, offline and waiting each have one quiet, precise place, also for screen readers
- [ ] The New task page uses the same composer
- [ ] Works by keyboard, in both looks and in a narrow window

## Facts

- Today the queue is plain text inside the composer, in `crates/desktop/src/ui/composer.rs`, and nothing can be changed or removed.
- `crates/messaging` has no way to change or remove a waiting follow-up. A row turns to `sending` when an agent takes it, so both must happen only while it is `waiting`, in one step.
- AgentMind never interrupts a session, so there is no "send now" for a busy one.
