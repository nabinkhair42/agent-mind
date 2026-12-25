# 23: When a session runs out of credit

**What to build:** A session whose account has no credit left does not lose work. Follow-ups wait, a person sees when the session can go on, and it goes on by itself.

**Blocked by:** 04

**Status:** claimed. The queue and the prompt box are built and merged. The board does not show used-up credit yet

- [ ] The board says that a session has no credit left, and until when, if the agent tells. The engine gives it: `Session.paused`, `Paused::Credit { until }`
- [x] Follow-ups to it wait and are sent once it can work again, each one once. Tried with stand-in agents
- [ ] After the person signs in to another account in the agent itself, the same session goes on with it
- [ ] When the agent cannot continue the session, a new one can start from what the graph knows about it

## Facts

- AgentMind stores no login and never switches accounts. The person does that in the agent.
- [The research of 25 December](../research-credit-kiro-antigravity.md) says how each agent reports a used-up limit, with links, and proposes the smallest build. Nothing in it was tried with a running agent.
- Claude Code and Codex name the time of the reset in the transcript. OpenCode does so only sometimes, Copilot never.
- How each agent reports it is in `src/turns.rs` and [docs/agents.md](../../../docs/agents.md#after-a-stop-an-error-or-used-up-credit).

## For the owner

- Should a follow-up be sent by itself as soon as there is credit again, or only after a click? Built: by itself a minute after the time that the agent named, and after a click when it named none. To always wait for a click, take out the last line of `PAUSED` in `src/turns.rs`.
