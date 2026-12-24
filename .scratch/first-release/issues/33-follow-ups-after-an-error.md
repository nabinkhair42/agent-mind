# 33: Follow-ups that an agent accepts and never answers

**What to build:** A follow-up is never shown as sent while it lies unread, and one failure never uses up the others.

**Blocked by:** `prompt-engine`, which changes the same queue

**Status:** ready

- [ ] **Copilot in VS Code:** after any error in a session, VS Code accepts a follow-up but does not start it until a person retries there. AgentMind says so, or lets VS Code go on first
- [ ] **Codex:** AgentMind hands over the next follow-up only when the one before is done, so a used-up limit takes one and not all
- [ ] Each has a test with a stand-in agent

## Facts

Read in the source of the installed versions on 25 December 2026, not seen in a running agent. Links are in [the research](../research-credit-kiro-antigravity.md), under Copilot and Codex.
