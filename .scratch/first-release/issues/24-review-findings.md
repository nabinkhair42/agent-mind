# 24: Findings of the first review

**What to build:** The problems that a review of the whole code found are gone.

**Blocked by:** None (can start immediately)

**Status:** claimed

- [x] Follow-ups work again after an update from the first version, whose queue had no sender
- [x] "Send again" keeps the teammate who wrote a follow-up, and refuses it when they were removed
- [x] A time far in the future no longer hides a session from the team or keeps it on top of the board
- [x] When Claude Code starts a task but does not name its session, AgentMind waits longer and says that the task runs
- [x] The folder that the Claude Code mod writes to exists before the first follow-up
- [ ] `Queued.session` and `LiveSession.cwd` are used or gone, after `speed` and `more-agents` are merged

## Known limits of a team

- AgentMind asks a teammate's computer only about the 100 oldest follow-ups that wait there. The others are asked about when those are done.
- A follow-up that was cut off while it went out cannot be removed for up to 6 days, because it may have arrived.
- A computer that was removed and joins again has a new key, so a follow-up from before can reach a session there twice.
- A member can make up 200 computers at one address. That address then gets about 3.5 MB in 40 seconds.
- A member can end the open invites of others by removing a computer, also a made-up one. A new invite works.
- When the last other computer of a team is removed and AgentMind is closed there soon after, the removed one may only see it as offline, because a computer without a team is not on the network. Its waiting follow-ups then fail after 7 days.

## Not looked at

The window, packaging, the tests of `sync` and `changes`, a full disk, and a damaged database.
