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

## Not looked at

The window, packaging, the tests of `sync` and `changes`, a full disk, and a damaged database.
