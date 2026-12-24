# 23: When a session runs out of credit

**What to build:** A session whose account has no credit left does not lose work. Follow-ups wait, a person sees when the session can go on, and it goes on by itself.

**Blocked by:** 04

**Status:** needs-info

- [ ] The board says that a session has no credit left, and until when, if the agent tells
- [ ] Follow-ups to it wait and are sent once it can work again, each one once
- [ ] After the person signs in to another account in the agent itself, the same session goes on with it
- [ ] When the agent cannot continue the session, a new one can start from what the graph knows about it

## Facts

- AgentMind stores no login and never switches accounts. The person does that in the agent.
- [The research of 25 December](../research-credit-kiro-antigravity.md) says how each agent reports a used-up limit, with links, and proposes the smallest build. Nothing in it was tried with a running agent.
- Claude Code and Codex name the time of the reset in the transcript. OpenCode does so only sometimes, Copilot never.
- Today AgentMind marks a follow-up as `sent` in all these cases. Codex starts every queued message at the limit, refuses each and drops it from its queue, so one limit can use up all that wait there.

## For the owner

- Should a follow-up be sent by itself as soon as there is credit again, or only after a click? Recommended: by itself when the agent named a time, else after a click on "Try now".
